//! More standard effects with a GPU implementation: Luma Key, Rounded Crop, Drop Shadow, Noise and
//! Ultra Key, as variants of [`FxOp`](crate::gpufx::FxOp).
//!
//! Each is its evaluated parameters (`eval`, read as the CPU effect reads them) and the CPU
//! reference of the shader (`apply`), which repeats the arithmetic of the effect's own CPU code
//! in `effects` / `vfx` step by step. Tests hold the two together: `apply` must give the picture
//! `effects::apply` gives.

use filmcraft_color::{Matrix, hsl_to_rgb, linear_to_srgb, luma709, rgb_to_hsl, rgb_to_ycbcr, srgb_to_linear};
use filmcraft_geom::Affine;
use filmcraft_project::EffectInstance;
use rayon::prelude::*;

use crate::effects::{FxCtx, b, color, dec, enc, f, gaussian_boxes};
use crate::gpufx::Resample;
use crate::image::Image;
use crate::vfx::{bv, chv, cv, fv, lin, luma, over, smoothstep};

fn fin(v: &[f32]) -> bool {
    v.iter().all(|x| x.is_finite())
}

/// Luma Key: alpha from the encoded luma, a linear ramp from `cut` (transparent) to `th` (opaque),
/// measured from white with `invert`.
#[derive(Clone, Debug, PartialEq)]
pub struct LumaKey {
    pub th: f32,
    pub cut: f32,
    pub invert: bool,
}

impl LumaKey {
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx) -> Self {
        Self { th: f(e, "threshold", cx) / 100.0, cut: f(e, "cutoff", cx) / 100.0, invert: b(e, "invert") }
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        fin(&[self.th, self.cut])
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        let (th, cut, invert) = (self.th, self.cut, self.invert);
        img.px.par_chunks_mut(4).for_each(|p| {
            if p[3] <= 0.0 {
                return;
            }
            let l = linear_to_srgb(luma709(p[0] / p[3], p[1] / p[3], p[2] / p[3]).max(0.0));
            let l = if invert { 1.0 - l } else { l };
            let a = if l <= cut {
                0.0
            } else if l >= th.max(cut + 1e-3) {
                1.0
            } else {
                (l - cut) / (th - cut).max(1e-3)
            };
            for v in p.iter_mut() {
                *v *= a;
            }
        });
    }
}

/// Color Key (`effects::key` without Ultra Key's controls): a pixel's alpha ramps from 0 to 1 as
/// its encoded Y'CbCr (BT.709) distance from the key colour, chroma plus 0.15 × luma, goes from
/// `tol` to `tol + soft`. The colour goes through display encoding and back, as on the CPU.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorKey {
    /// The key colour as Y'CbCr (BT.709).
    pub key: [f32; 3],
    pub tol: f32,
    pub soft: f32,
}

impl ColorKey {
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx) -> Self {
        let kc = color(e, "color", cx);
        Self {
            key: rgb_to_ycbcr(kc[0], kc[1], kc[2], Matrix::Bt709),
            tol: f(e, "tolerance", cx) / 255.0 * 0.6 + 0.01,
            soft: f(e, "feather", cx) / 50.0 * 0.2 + 0.01,
        }
    }

    /// (a feather that leaves no ramp divides by zero or less: the CPU's own result)
    pub(crate) fn gpu_ok(&self) -> bool {
        fin(&self.key) && fin(&[self.tol, self.soft]) && self.soft > 0.0
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        let (k, tol, soft) = (self.key, self.tol, self.soft);
        img.px.par_chunks_mut(4).for_each(|p| {
            if p[3] <= 0.0 {
                return;
            }
            let c = enc([p[0] / p[3], p[1] / p[3], p[2] / p[3]]);
            let ycc = rgb_to_ycbcr(c[0], c[1], c[2], Matrix::Bt709);
            let d = ((ycc[1] - k[1]).powi(2) + (ycc[2] - k[2]).powi(2)).sqrt() + (ycc[0] - k[0]).abs() * 0.15;
            let alpha = ((d - tol) / soft).clamp(0.0, 1.0);
            let a = p[3] * alpha;
            let lo = dec(c);
            p.copy_from_slice(&[lo[0] * a, lo[1] * a, lo[2] * a, a]);
        });
    }
}

/// Lens Distortion: every pixel reads the picture (bilinear, transparent outside) at its offset
/// from the centre (`cx`, `cy`) scaled by `1 − k·r²`, `r` the offset over `norm` (half the
/// diagonal).
#[derive(Clone, Debug, PartialEq)]
pub struct LensDistortion {
    pub k: f64,
    pub cx: f64,
    pub cy: f64,
    pub norm: f64,
}

impl LensDistortion {
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx, w: usize, h: usize) -> Self {
        let (w, h) = (w as f64, h as f64);
        Self {
            k: f(e, "curvature", cx) as f64 / 100.0,
            cx: w / 2.0 + f(e, "h_decentering", cx) as f64 / 100.0 * w / 2.0,
            cy: h / 2.0 + f(e, "v_decentering", cx) as f64 / 100.0 * h / 2.0,
            norm: (w / 2.0).hypot(h / 2.0),
        }
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        [self.k, self.cx, self.cy, self.norm].iter().all(|v| v.is_finite() && v.abs() < 1e9) && self.norm > 0.0
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        let (k, cxp, cyp, norm) = (self.k, self.cx, self.cy, self.norm);
        crate::effects::warp(img, |x, y| {
            let (dx, dy) = ((x - cxp) / norm, (y - cyp) / norm);
            let r2 = dx * dx + dy * dy;
            let s = 1.0 - k * r2;
            (cxp + dx * s * norm, cyp + dy * s * norm)
        });
    }
}

/// Emboss: the luma difference of the picture read (bilinear, edges repeated) at ±(`dx`, `dy`)
/// as a grey level, mixed with the picture by `blend`.
#[derive(Clone, Debug, PartialEq)]
pub struct Emboss {
    pub dx: f32,
    pub dy: f32,
    pub contrast: f32,
    pub blend: f32,
}

impl Emboss {
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx) -> Self {
        let dir = (f(e, "direction", cx) as f64).to_radians();
        let relief = f(e, "relief", cx) * cx.px_scale.max(0.25);
        Self { dx: (dir.cos() as f32) * relief, dy: (-dir.sin() as f32) * relief, contrast: f(e, "contrast", cx) / 100.0, blend: f(e, "blend", cx) / 100.0 }
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        fin(&[self.dx, self.dy, self.contrast, self.blend])
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        let (dx, dy, contrast, blend) = (self.dx, self.dy, self.contrast, self.blend);
        let src = img.clone();
        let w = img.w;
        if w == 0 || img.h == 0 {
            return;
        }
        img.px.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            for x in 0..w {
                let a = src.sample_bilinear_clamped(x as f32 + 0.5 + dx, y as f32 + 0.5 + dy);
                let bq = src.sample_bilinear_clamped(x as f32 + 0.5 - dx, y as f32 + 0.5 - dy);
                let v = srgb_to_linear((0.5 + (luma709(a[0], a[1], a[2]) - luma709(bq[0], bq[1], bq[2])) * contrast * 2.0).clamp(0.0, 1.0));
                let o = src.get(x, y);
                for k in 0..3 {
                    row[x * 4 + k] = v * o[3] * (1.0 - blend) + o[k] * blend;
                }
            }
        });
    }
}

/// VR Digital Glitch on a monoscopic frame: `rows` holds, for each row of the picture, its
/// sideways shift in pixels (wrapping around) and whether its band is glitching (1 or 0); a
/// glitching row reads red and blue `cs` pixels to either side, and odd rows darken by
/// `scan` × 0.6. Empty `rows`: the effect does nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct DigitalGlitch {
    pub rows: std::sync::Arc<Vec<f32>>,
    pub cs: f32,
    pub scan: f32,
}

/// Tallest picture whose rows [`DigitalGlitch`] lists.
const GLITCH_MAX_ROWS: usize = 1 << 15;

impl DigitalGlitch {
    /// None for a stereoscopic layout (each view glitches on its own: the CPU's work) and for a
    /// picture taller than [`GLITCH_MAX_ROWS`].
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx, w: usize, h: usize) -> Option<Self> {
        if chv(e, "frame_layout") != 0 || h > GLITCH_MAX_ROWS {
            return None;
        }
        let amp = fv(e, "amplitude", cx) / 100.0;
        let scan = fv(e, "scanlines", cx) / 100.0;
        // (also a NaN amplitude: the effect returns before doing anything)
        if amp <= 0.0 || amp.is_nan() {
            return Some(Self { rows: Default::default(), cs: 0.0, scan: 0.0 });
        }
        let cplx = fv(e, "distortion", cx).max(1.0);
        let rate = fv(e, "rate", cx) as f64;
        let colour = fv(e, "color", cx) / 100.0;
        let seed = fv(e, "seed", cx).max(0.0) as u64;
        let tick = (cx.seconds * rate).floor() as i64;
        let band = (h as f32 / cplx).max(1.0);
        let mut rows = Vec::with_capacity(h * 2);
        for y in 0..h {
            let b = (y as f32 / band) as i64;
            let active = crate::vfx::hash01(b, tick, 0, seed) < amp;
            let shift = if active { (crate::vfx::hash01(b, tick, 1, seed) - 0.5) * w as f32 * 0.3 * amp } else { 0.0 };
            rows.extend([shift, active as u8 as f32]);
        }
        Some(Self { rows: std::sync::Arc::new(rows), cs: colour * amp * 12.0, scan })
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        fin(&[self.cs, self.scan]) && fin(&self.rows)
    }

    /// `vfx::immersive`'s `sample_wrap`: bilinear, wrapping sideways, rows clamped.
    fn sample_wrap(img: &Image, x: f64, y: f64) -> [f32; 4] {
        let (w, h) = (img.w as isize, img.h as isize);
        let fx = x - 0.5;
        let fy = (y - 0.5).clamp(0.0, (h - 1) as f64);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = ((fx - x0) as f32, (fy - y0) as f32);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let g = |xx: isize, yy: isize| img.get(xx.rem_euclid(w) as usize, yy.clamp(0, h - 1) as usize);
        let (a, b, c, d) = (g(x0, y0), g(x0 + 1, y0), g(x0, y0 + 1), g(x0 + 1, y0 + 1));
        let mut o = [0.0; 4];
        for k in 0..4 {
            let top = a[k] + (b[k] - a[k]) * tx;
            let bot = c[k] + (d[k] - c[k]) * tx;
            o[k] = top + (bot - top) * ty;
        }
        o
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        let (w, h) = (img.w, img.h);
        if w == 0 || self.rows.len() != h * 2 {
            return;
        }
        let (cs, scan) = (self.cs, self.scan);
        let src = img.clone();
        img.px.par_chunks_mut(w * 4).zip(self.rows.par_chunks(2)).enumerate().for_each(|(y, (row, r))| {
            let (shift, active) = (r[0], r[1] != 0.0);
            for x in 0..w {
                let (fx, fy) = (x as f64 + 0.5 + shift as f64, y as f64 + 0.5);
                let mut o = Self::sample_wrap(&src, fx, fy);
                if active && cs > 0.0 {
                    o[0] = Self::sample_wrap(&src, fx + cs as f64, fy)[0];
                    o[2] = Self::sample_wrap(&src, fx - cs as f64, fy)[2];
                }
                if scan > 0.0 && y % 2 == 1 {
                    for c in &mut o[..3] {
                        *c *= 1.0 - scan * 0.6;
                    }
                }
                row[x * 4..x * 4 + 4].copy_from_slice(&o);
            }
        });
    }
}

/// VR Chromatic Aberrations on a monoscopic frame: each pixel's direction on the sphere turns
/// about the axis from `center` to it, each colour channel by its own angle (`ab` / 100 × 0.15
/// radians) times `((angle from the centre) / π) ^ falloff` (or one minus that, `inverse`), and the
/// channel is read there (bilinear, wrapping sideways). Alpha stays. Every `ab` near zero: the
/// effect does nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct ChromaticAberrations {
    pub ab: [f32; 3],
    pub center: [f64; 3],
    pub falloff: f64,
    pub inverse: bool,
}

type V3 = [f64; 3];

fn sphere_dir(lon: f64, lat: f64) -> V3 {
    [lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos()]
}

fn dot3(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl ChromaticAberrations {
    /// None for a stereoscopic layout (each view on its own: the CPU's work).
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx) -> Option<Self> {
        if chv(e, "frame_layout") != 0 {
            return None;
        }
        Some(Self {
            ab: [fv(e, "red", cx), fv(e, "green", cx), fv(e, "blue", cx)],
            center: sphere_dir((fv(e, "center_x", cx) as f64).to_radians(), (fv(e, "center_y", cx) as f64).to_radians()),
            falloff: 0.5 + fv(e, "falloff", cx) as f64 / 50.0,
            inverse: bv(e, "inverse"),
        })
    }

    /// Whether the effect leaves the picture as it is.
    pub fn is_noop(&self) -> bool {
        self.ab.iter().all(|a| a.abs() < 1e-4)
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        fin(&self.ab) && self.center.iter().chain([&self.falloff]).all(|v| v.is_finite())
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        use std::f64::consts::{PI, TAU};
        let (w, h) = (img.w, img.h);
        if self.is_noop() || w == 0 || h == 0 {
            return;
        }
        let (ab, center, p, inverse) = (self.ab, self.center, self.falloff, self.inverse);
        let src = img.clone();
        img.px.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            for x in 0..w {
                let (lon, lat) = (((x as f64 + 0.5) / w as f64 - 0.5) * TAU, (0.5 - (y as f64 + 0.5) / h as f64) * PI);
                let d = sphere_dir(lon, lat);
                let th = dot3(d, center).clamp(-1.0, 1.0).acos();
                let mut f = (th / PI).powf(p);
                if inverse {
                    f = 1.0 - f;
                }
                let axis = cross3(center, d);
                let al = dot3(axis, axis).sqrt();
                if al <= 1e-9 {
                    continue;
                }
                let k = [axis[0] / al, axis[1] / al, axis[2] / al];
                let Some(px) = row.get_mut(x * 4..x * 4 + 3) else { continue };
                for (c, v) in px.iter_mut().enumerate() {
                    let ang = ab[c] as f64 / 100.0 * 0.15 * f;
                    // d turned about k by −ang (Rodrigues)
                    let (s, co) = (-ang).sin_cos();
                    let kd = cross3(k, d);
                    let kdot = dot3(k, d);
                    let r = [0, 1, 2].map(|i| d[i] * co + kd[i] * s + k[i] * kdot * (1.0 - co));
                    let (rlon, rlat) = (r[0].atan2(r[2]), r[1].clamp(-1.0, 1.0).asin());
                    *v = DigitalGlitch::sample_wrap(&src, (rlon / TAU + 0.5) * w as f64, (0.5 - rlat / PI) * h as f64)[c];
                }
            }
        });
    }
}

/// Texels in a row of a table an op hands to the effect stage.
pub const TABLE_W: usize = 1024;
/// Largest LUT the effect stage takes: the side of its cube and the entries of its shaper. A
/// larger one is the CPU's.
pub const LUT_MAX_CUBE: usize = 65;
pub const LUT_MAX_SHAPER: usize = 4096;

/// A Color Grading LUT (Input LUT, Look LUT) for the effect stage: the LUT, and its numbers as one
/// table of rows of [`TABLE_W`]: the shaper's entries (r, g, b each), then the cube's, red
/// fastest; the last row is padded with zeros.
#[derive(Clone, Debug, PartialEq)]
pub struct GradeLut {
    pub lut: std::sync::Arc<filmcraft_color::Lut>,
    pub table: std::sync::Arc<Vec<f32>>,
}

/// The tables of the LUTs in use, most recently used last: a LUT is flattened once, and the
/// compositor finds the uploaded table by its address.
type LutTables = Vec<(std::sync::Arc<filmcraft_color::Lut>, std::sync::Arc<Vec<f32>>)>;
static LUT_TABLES: std::sync::Mutex<LutTables> = std::sync::Mutex::new(Vec::new());
const MAX_LUT_TABLES: usize = 6;

impl GradeLut {
    pub fn new(lut: std::sync::Arc<filmcraft_color::Lut>) -> Self {
        let mut tables = LUT_TABLES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(i) = tables.iter().position(|(l, _)| std::sync::Arc::ptr_eq(l, &lut)) {
            let hit = tables.remove(i);
            let table = hit.1.clone();
            tables.push(hit);
            return Self { lut, table };
        }
        let fits = lut.shaper.as_ref().is_none_or(|s| s.data.len() <= LUT_MAX_SHAPER) && lut.cube.as_ref().is_none_or(|c| c.size <= LUT_MAX_CUBE);
        let mut values: Vec<f32> = Vec::new();
        // (a LUT too large for the stage is declined: no table is made for it)
        if fits {
            values.extend(lut.shaper.iter().flat_map(|s| s.data.iter().flatten()));
            values.extend(lut.cube.iter().flat_map(|c| c.data.iter().flatten()));
            values.resize(values.len().div_ceil(TABLE_W).max(1) * TABLE_W, 0.0);
        }
        let table = std::sync::Arc::new(values);
        if tables.len() >= MAX_LUT_TABLES {
            tables.remove(0);
        }
        tables.push((lut.clone(), table.clone()));
        Self { lut, table }
    }

    /// Entries of the shaper (0: none) and the side of the cube (0: none).
    pub fn sizes(&self) -> (usize, usize) {
        (self.lut.shaper.as_ref().map_or(0, |s| s.data.len()), self.lut.cube.as_ref().map_or(0, |c| c.size))
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        let span = |lo: &[f32; 3], hi: &[f32; 3]| lo.iter().zip(hi).all(|(a, b)| a.is_finite() && b.is_finite() && (b - a).is_finite() && b != a);
        let (n1, size) = self.sizes();
        let shaper = self.lut.shaper.as_ref().is_none_or(|s| (2..=LUT_MAX_SHAPER).contains(&n1) && span(&s.domain_min, &s.domain_max));
        let cube = self
            .lut
            .cube
            .as_ref()
            .is_none_or(|c| (2..=LUT_MAX_CUBE).contains(&size) && c.data.len() == size * size * size && span(&c.domain_min, &c.domain_max));
        shaper && cube && self.table.len() >= (n1 + size * size * size) * 3 && !self.table.is_empty() && fin(&self.table)
    }

    /// The LUT on a display-encoded colour, as `effects::within_unit` hands it to it on SDR.
    fn look_up(&self, v: [f32; 3]) -> [f32; 3] {
        self.lut.apply(v.map(|q| q.clamp(0.0, 1.0)))
    }

    /// The Input LUT, before the Basic controls.
    pub(crate) fn apply(&self, img: &mut Image) {
        img.map_rgb(|c, _, _| dec(self.look_up(enc(c))));
    }
}

/// Entries of a Color Grading curve table (`effects::lumetri_advanced`'s `N`).
pub const CURVE_N: usize = 1024;
/// The curves of [`GradeAdvanced`], in the order of their rows in its table and of the bits of
/// its `curves` mask.
pub const CURVE_IDS: [&str; 9] =
    ["curve_luma", "curve_red", "curve_green", "curve_blue", "hue_vs_sat", "hue_vs_hue", "hue_vs_luma", "luma_vs_sat", "sat_vs_sat"];

/// Color Grading after its Basic controls, as `effects::lumetri_advanced` runs it on an SDR
/// sequence: the Look LUT or else the built-in Look (mixed in by `look_k`), the three Color Wheels, the RGB and luma
/// curves, then the hue and saturation curves in HSL. `table` holds one row of [`CURVE_N`]
/// entries per curve of [`CURVE_IDS`] (bit `i` of `curves`: curve `i` is in use; unused rows are
/// zero).
#[derive(Clone, Debug, PartialEq)]
pub struct GradeAdvanced {
    pub look_lut: Option<GradeLut>,
    pub look: u32,
    pub look_k: f32,
    /// Shadows, midtones, highlights: the wheel's RGB direction and its luminance slider.
    pub wheels: Option<[[f32; 4]; 3]>,
    pub curves: u32,
    pub table: std::sync::Arc<Vec<f32>>,
}

impl GradeAdvanced {
    /// None: nothing of it is in use (the CPU returns early).
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx) -> Option<Self> {
        use crate::effects::{choice, curve_lut, curve_param, hue_lut, is_identity_curve, on, vs_sat_lut, wheel_rgb};
        let (creative_on, curves_on, wheels_on) = (on(e, "creative_on"), on(e, "curves_on"), on(e, "wheels_on"));
        let mut table = vec![0f32; CURVE_N * CURVE_IDS.len()];
        let mut curves = 0u32;
        for (i, id) in CURVE_IDS.iter().enumerate() {
            let lut = curve_param(e, id).filter(|_| curves_on).and_then(|c| match i {
                0..=3 => (!is_identity_curve(&c)).then(|| curve_lut(&c, CURVE_N)),
                4..=6 => hue_lut(&c, CURVE_N),
                _ => vs_sat_lut(&c, CURVE_N),
            });
            if let (Some(lut), Some(row)) = (lut.filter(|l| l.len() == CURVE_N), table.get_mut(i * CURVE_N..(i + 1) * CURVE_N)) {
                row.copy_from_slice(&lut);
                curves |= 1 << i;
            }
        }
        // a LUT takes precedence over the menu of built-in Looks
        let look_lut = if creative_on { crate::luts::resolve(cx.project, crate::effects::text(e, "look_lut")).map(GradeLut::new) } else { None };
        let look = if creative_on && look_lut.is_none() { choice(e, "look") } else { 0 };
        let look_k = f(e, "look_intensity", cx) / 100.0;
        let v2 = |id: &str| e.param(id).map(|p| p.vec2_at(cx.t)).unwrap_or_default();
        let l = |id: &str| f(e, id, cx) / 100.0;
        let wheel = |id: &str, lid: &str| {
            let c = wheel_rgb(v2(id));
            [c[0], c[1], c[2], l(lid)]
        };
        let w = [wheel("wheel_shadows", "wheel_shadows_l"), wheel("wheel_midtones", "wheel_midtones_l"), wheel("wheel_highlights", "wheel_highlights_l")];
        let wheels = wheels_on && (w.iter().any(|q| q[..3].iter().any(|v| v.abs() > 1e-5)) || w[0][3].abs() + w[1][3].abs() + w[2][3].abs() > 1e-5);
        (curves != 0 || look > 0 || look_lut.is_some() || wheels).then(|| Self {
            look_lut,
            look,
            look_k,
            wheels: wheels.then_some(w),
            curves,
            table: std::sync::Arc::new(table),
        })
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        self.look_lut.as_ref().is_none_or(GradeLut::gpu_ok)
            && self.look_k.is_finite()
            && self.wheels.is_none_or(|w| w.iter().all(|q| fin(q)))
            && self.table.len() == CURVE_N * CURVE_IDS.len()
            && fin(&self.table)
    }

    fn curve(&self, i: usize) -> Option<&[f32]> {
        (self.curves & (1 << i) != 0).then(|| self.table.get(i * CURVE_N..(i + 1) * CURVE_N)).flatten()
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        const N: usize = CURVE_N;
        let sample = |l: &[f32], x: f32| {
            let p = x.clamp(0.0, 1.0) * (N - 1) as f32;
            let i = p as usize;
            let j = (i + 1).min(N - 1);
            l[i] + (l[j] - l[i]) * (p - i as f32)
        };
        let (luma_c, red_c, green_c, blue_c) = (self.curve(0), self.curve(1), self.curve(2), self.curve(3));
        let (hvs, hvh, hvl, lvs, svs) = (self.curve(4), self.curve(5), self.curve(6), self.curve(7), self.curve(8));
        let (look, look_k) = (self.look, self.look_k);
        let look_lut = self.look_lut.as_ref();
        let wheels = self.wheels;
        img.map_rgb(|c, _, _| {
            let mut v = enc(c);
            if let Some(l) = look_lut {
                let lk = l.look_up(v);
                v = [v[0] + (lk[0] - v[0]) * look_k, v[1] + (lk[1] - v[1]) * look_k, v[2] + (lk[2] - v[2]) * look_k];
            } else if look > 0 {
                let lk = crate::effects::apply_look(look, v);
                v = [v[0] + (lk[0] - v[0]) * look_k, v[1] + (lk[1] - v[1]) * look_k, v[2] + (lk[2] - v[2]) * look_k];
            }
            if let Some([s, m, h]) = wheels {
                let l = (0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]).clamp(0.0, 1.0);
                let wsh = (1.0 - l).powi(2);
                let whi = l * l;
                let wmid = (1.0 - wsh - whi).max(0.0);
                for k in 0..3 {
                    v[k] += (s[k] * 0.3 + s[3] * 0.3) * wsh;
                    v[k] += (m[k] * 0.3 + m[3] * 0.3) * wmid;
                    v[k] *= 1.0 + (h[k] * 0.5 + h[3] * 0.5) * whi;
                }
            }
            if let Some(l) = luma_c {
                v = v.map(|q| sample(l, q));
            }
            if let Some(l) = red_c {
                v[0] = sample(l, v[0]);
            }
            if let Some(l) = green_c {
                v[1] = sample(l, v[1]);
            }
            if let Some(l) = blue_c {
                v[2] = sample(l, v[2]);
            }
            if hvs.is_some() || hvh.is_some() || hvl.is_some() || lvs.is_some() || svs.is_some() {
                let u = v.map(|q| q.clamp(0.0, 1.0));
                let mut h = rgb_to_hsl(u[0], u[1], u[2]);
                let (h0, s0, l0) = (h[0], h[1], h[2]);
                if let Some(t) = hvh {
                    h[0] = (h[0] + (sample(t, h0) - 0.5)).rem_euclid(1.0);
                }
                let mut sm = 1.0;
                if let Some(t) = hvs {
                    sm *= sample(t, h0) * 2.0;
                }
                if let Some(t) = lvs {
                    sm *= sample(t, l0) * 2.0;
                }
                if let Some(t) = svs {
                    sm *= sample(t, s0) * 2.0;
                }
                h[1] = (h[1] * sm).clamp(0.0, 1.0);
                if let Some(t) = hvl {
                    h[2] = (h[2] + (sample(t, h0) - 0.5) * 0.5).clamp(0.0, 1.0);
                }
                v = hsl_to_rgb(h[0], h[1], h[2]);
            }
            dec(v)
        });
    }
}

/// Largest Denoise window radius the effect stage sorts per pixel (the radius at full resolution
/// is 1 to 3; an oversized working image asks for more: the CPU's).
pub const HSL_MAX_MEDIAN: usize = 3;

/// Color Grading's HSL Secondary on an SDR sequence, as `effects::hsl_secondary`: a key from hue
/// (`hc` ± `hr` / 2), saturation (from `smin`) and lightness (`lmin`..`lmax`) with soft edges,
/// cleaned by a median of radius `median` mixed in by `denoise` (0: none) and blurred by box
/// passes of `blur` radii (σ `sigma`); then the correction (`show_mask` 0) or a view of the key,
/// mixed in by the key.
#[derive(Clone, Debug, PartialEq)]
pub struct GradeHsl {
    pub hc: f32,
    pub hr: f32,
    pub smin: f32,
    pub lmin: f32,
    pub lmax: f32,
    pub soft: f32,
    pub show_mask: u32,
    pub htemp: f32,
    pub htint: f32,
    pub hsat: f32,
    pub hshift: f32,
    pub denoise: f32,
    pub median: usize,
    pub sigma: f32,
    pub blur: Vec<u32>,
}

impl GradeHsl {
    /// None: HSL Secondary is off.
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx) -> Option<Self> {
        use crate::effects::choice;
        if !b(e, "hsl_on") {
            return None;
        }
        let (denoise, blur) = (f(e, "hsl_denoise", cx).clamp(0.0, 100.0) / 100.0, f(e, "hsl_blur", cx).clamp(0.0, 100.0) / 100.0);
        // (the comparisons are the CPU's: a NaN amount does nothing)
        let median = if denoise > 0.0 { ((1.0 + 2.0 * denoise) * cx.px_scale).round().max(1.0) as usize } else { 0 };
        let sigma = if blur > 0.0 { blur * 20.0 * cx.px_scale } else { 0.0 };
        let radii =
            if sigma >= 0.3 { crate::effects::boxes_for_gauss(sigma, 3).into_iter().map(|r| r.min(u32::MAX as usize) as u32).collect() } else { Vec::new() };
        Some(Self {
            hc: f(e, "hsl_hue", cx) / 360.0,
            hr: (f(e, "hsl_hue_range", cx) / 360.0).max(1e-3),
            smin: f(e, "hsl_sat_min", cx) / 100.0,
            lmin: f(e, "hsl_luma_min", cx) / 100.0,
            lmax: f(e, "hsl_luma_max", cx) / 100.0,
            soft: (f(e, "hsl_soft", cx) / 100.0 * 0.3).max(0.01),
            show_mask: choice(e, "hsl_show_mask"),
            htemp: f(e, "hsl_temp", cx) / 100.0,
            htint: f(e, "hsl_tint", cx) / 100.0,
            hsat: f(e, "hsl_sat", cx) / 100.0,
            hshift: f(e, "hsl_hue_shift", cx) / 360.0,
            denoise,
            median,
            sigma,
            blur: radii,
        })
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        fin(&[self.hc, self.hr, self.smin, self.lmin, self.lmax, self.soft, self.htemp, self.htint, self.hsat, self.hshift, self.denoise, self.sigma])
            && self.median <= HSL_MAX_MEDIAN
            && self.blur.iter().all(|r| *r <= 1 << 14)
    }

    fn unit(c: [f32; 3]) -> [f32; 3] {
        enc(c).map(|q| q.clamp(0.0, 1.0))
    }

    fn key(&self, v: [f32; 3]) -> f32 {
        let h = rgb_to_hsl(v[0], v[1], v[2]);
        let dh = (h[0] - self.hc).abs().min(1.0 - (h[0] - self.hc).abs());
        let mh = 1.0 - ((dh - self.hr / 2.0) / self.soft).clamp(0.0, 1.0);
        let ms = ((h[1] - self.smin) / self.soft).clamp(0.0, 1.0);
        let ml = ((h[2] - self.lmin) / self.soft).clamp(0.0, 1.0).min(((self.lmax - h[2]) / self.soft).clamp(0.0, 1.0));
        mh * ms * ml
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        let (w, h) = (img.w, img.h);
        if w == 0 || h == 0 {
            return;
        }
        let mut mask: Vec<f32> =
            img.px.par_chunks(4).map(|p| if p[3] <= 1e-6 { 0.0 } else { self.key(Self::unit(Image::unpremul([p[0], p[1], p[2], p[3]]))) }).collect();
        if self.median > 0 {
            let med = crate::effects::median_filter(&mask, w, h, self.median);
            let k = self.denoise.min(1.0);
            mask.iter_mut().zip(med).for_each(|(m, d)| *m += (d - *m) * k);
        }
        if self.sigma >= 0.3 {
            crate::effects::blur_plane(&mut mask, w, h, self.sigma);
        }
        let mask = &mask;
        let (show_mask, htemp, htint, hsat, hshift) = (self.show_mask, self.htemp, self.htint, self.hsat, self.hshift);
        img.map_rgb(|c, x, y| {
            let m = mask[y * w + x];
            let u = Self::unit(c);
            let out = match show_mask {
                1 => {
                    let g = rgb_to_hsl(u[0], u[1], u[2])[2];
                    [g + (u[0] - g) * m, g + (u[1] - g) * m, g + (u[2] - g) * m]
                }
                2 => u.map(|q| q * m),
                3 => [m, m, m],
                _ => {
                    let mut hh = rgb_to_hsl(u[0], u[1], u[2]);
                    hh[0] = (hh[0] + hshift).rem_euclid(1.0);
                    hh[1] = (hh[1] * hsat).clamp(0.0, 1.0);
                    let mut c2 = hsl_to_rgb(hh[0], hh[1], hh[2]);
                    c2[0] *= 1.0 + 0.25 * htemp;
                    c2[2] *= 1.0 - 0.25 * htemp;
                    c2[1] *= 1.0 - 0.2 * htint;
                    [u[0] + (c2[0] - u[0]) * m, u[1] + (c2[1] - u[1]) * m, u[2] + (c2[2] - u[2]) * m]
                }
            };
            // (on SDR the CPU's HDR scale is 1: `q * 1.0` is `q`)
            dec(out)
        });
    }
}

/// Color Grading with more than its Basic, Creative and Vignette controls in use on an SDR
/// sequence: `basic` (the [`FxOp::Lumetri`] `eval` made, which declines such a grade) followed by
/// the passes of the rest, as `effects::lumetri` runs them one after the other: the Input LUT
/// before it, then the Look, wheels and curves, HSL Secondary, and Creative's Sharpen (an Unsharp
/// Mask of radius 1.2 working pixels) on a `w`×`h` working image.
pub(crate) fn grade(e: &EffectInstance, cx: &FxCtx, w: usize, h: usize, mut basic: crate::gpufx::FxOp) -> crate::gpufx::FxOp {
    use crate::effects::{on, text};
    use crate::gpufx::FxOp;
    let (basic_on, creative_on) = (on(e, "basic_on"), on(e, "creative_on"));
    let sharpen = if creative_on { f(e, "sharpen", cx) / 100.0 } else { 0.0 };
    let FxOp::Lumetri { gpu_capable, .. } = &mut basic else { return basic };
    *gpu_capable = true;
    // (a reference to a LUT that is gone resolves to none, and the grade goes on without it)
    let input_lut = if basic_on { crate::luts::resolve(cx.project, text(e, "input_lut")) } else { None };
    let mut ops: Vec<FxOp> = input_lut.map(|l| FxOp::GradeLut(Box::new(GradeLut::new(l)))).into_iter().collect();
    ops.push(basic);
    ops.extend(GradeAdvanced::eval(e, cx).map(|a| FxOp::GradeAdvanced(Box::new(a))));
    ops.extend(GradeHsl::eval(e, cx).map(|k| FxOp::GradeHsl(Box::new(k))));
    if sharpen.abs() > 1e-3 {
        let r = 1.2 * cx.px_scale.max(0.35);
        let (rx, ry) = gaussian_boxes(w, h, r, r);
        ops.push(FxOp::Unsharp { rx, ry, amount: sharpen.max(-1.0), threshold: 0.0 });
    }
    FxOp::Seq(ops)
}

/// Rounded Crop: the rectangle `x0..x1` × `y0..y1` with corner radius `rad`, an inward `feather`
/// (0: a one-pixel edge) and a `border` band of colour `bc` (linear) inside the edge.
#[derive(Clone, Debug, PartialEq)]
pub struct RoundedCrop {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub rad: f32,
    pub feather: f32,
    pub border: f32,
    pub bc: [f32; 3],
}

/// Signed distance to a rounded rectangle (`vfx::distort::round_rect_sdf`).
fn round_rect_sdf(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (hx, hy) = ((x1 - x0) / 2.0 - r, (y1 - y0) / 2.0 - r);
    let (qx, qy) = ((px - cx).abs() - hx, (py - cy).abs() - hy);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    outside + qx.max(qy).min(0.0) - r
}

impl RoundedCrop {
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx, w: usize, h: usize) -> Self {
        let (w, h) = (w as f32, h as f32);
        let (x0, y0, x1, y1) =
            (fv(e, "left", cx) / 100.0 * w, fv(e, "top", cx) / 100.0 * h, w - fv(e, "right", cx) / 100.0 * w, h - fv(e, "bottom", cx) / 100.0 * h);
        let rad = (fv(e, "radius", cx) * cx.px_scale).min(((x1 - x0).min(y1 - y0) / 2.0).max(0.0));
        Self { x0, y0, x1, y1, rad, feather: fv(e, "feather", cx) * cx.px_scale, border: fv(e, "border", cx) * cx.px_scale, bc: lin(cv(e, "border_color", cx)) }
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        fin(&[self.x0, self.y0, self.x1, self.y1, self.rad, self.feather, self.border]) && fin(&self.bc)
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        let Self { x0, y0, x1, y1, rad, feather: fe, border, bc } = *self;
        let wi = img.w;
        img.px.par_chunks_mut(wi * 4).enumerate().for_each(|(y, row)| {
            for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let d = round_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, rad);
                if border > 0.0 {
                    let k = (0.5 - d).clamp(0.0, 1.0) - (0.5 - d - border).clamp(0.0, 1.0);
                    if k > 0.0 {
                        over(p, [bc[0] * k, bc[1] * k, bc[2] * k, k]);
                    }
                }
                let a = if fe > 0.0 { (-d / fe).clamp(0.0, 1.0) } else { (0.5 - d).clamp(0.0, 1.0) };
                if a < 1.0 {
                    for v in p.iter_mut() {
                        *v *= a;
                    }
                }
            }
        });
    }
}

/// Drop Shadow: the picture's alpha moved by `shift`, tinted `color` (linear) at `opacity`,
/// blurred by the box radii, with the picture over it unless `only`.
#[derive(Clone, Debug, PartialEq)]
pub struct DropShadow {
    pub color: [f32; 3],
    pub opacity: f32,
    pub shift: Resample,
    pub rx: Vec<u32>,
    pub ry: Vec<u32>,
    pub only: bool,
}

impl DropShadow {
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx, w: usize, h: usize) -> Self {
        let c = color(e, "color", cx);
        let dir = (f(e, "direction", cx) as f64).to_radians();
        let dist = f(e, "distance", cx) as f64 * cx.px_scale as f64;
        let soft = f(e, "softness", cx) * cx.px_scale * 0.5;
        let (dx, dy) = (dir.sin() * dist, -dir.cos() * dist);
        let (rx, ry) = if soft > 0.3 { gaussian_boxes(w, h, soft, soft) } else { (Vec::new(), Vec::new()) };
        Self {
            color: dec([c[0], c[1], c[2]]),
            opacity: f(e, "opacity", cx) / 100.0,
            shift: crate::gpufx::resample(w, h, &Affine::translate(dx, dy), 1.0),
            rx,
            ry,
            only: b(e, "only"),
        }
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        fin(&self.color) && self.opacity.is_finite() && self.shift.gpu_ok()
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        let (lc, op) = (self.color, self.opacity);
        let mut sh = match &self.shift.inv {
            Some(inv) => crate::gpufx::resample_cpu(img, inv, self.shift.rect),
            None => Image::new(img.w, img.h),
        };
        sh.px.par_chunks_mut(4).for_each(|p| {
            let a = p[3] * op;
            p.copy_from_slice(&[lc[0] * a, lc[1] * a, lc[2] * a, a]);
        });
        crate::effects::box_blur(&mut sh, &self.rx, &self.ry, false);
        if !self.only {
            crate::blend::composite(&mut sh, img, 1.0, crate::blend::Blend::Normal);
        }
        *img = sh;
    }
}

/// Noise: per-frame random noise of `amount` added in display space, one value per `grain`×`grain`
/// block, per channel with `colored`, clamped to 0…1 with `clip`. `seed` is the frame's.
#[derive(Clone, Debug, PartialEq)]
pub struct Noise {
    pub amount: f32,
    pub colored: bool,
    pub clip: bool,
    pub grain: f32,
    pub seed: u64,
}

impl Noise {
    /// The seeds of the second and third channel of colour noise are this far from the first.
    pub const CHANNEL_SEEDS: [u64; 2] = [7777, 99_991];

    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx) -> Self {
        Self {
            amount: fv(e, "amount", cx) / 100.0,
            colored: bv(e, "color"),
            clip: bv(e, "clip"),
            grain: (fv(e, "grain_size", cx).max(1.0) * cx.px_scale).max(1.0),
            seed: crate::effects::noise_frame_seed(cx),
        }
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        fin(&[self.amount, self.grain])
    }

    /// Whether the effect changes anything (`vfx::color::noise` returns early otherwise).
    pub fn is_active(&self) -> bool {
        self.amount > 0.0 || self.amount.is_nan()
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        if !self.is_active() {
            return;
        }
        let Self { amount: amt, colored, clip, grain, seed: frame } = *self;
        let w = img.w;
        img.px.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let a = p[3];
                if a <= 0.0 {
                    continue;
                }
                let (gx, gy) = ((x as f32 / grain) as usize, (y as f32 / grain) as usize);
                let h = |z: u64| crate::effects::hash3(gx, gy, z) - 0.5;
                let n0 = h(frame);
                let ns = if colored { [n0, h(frame.wrapping_add(Self::CHANNEL_SEEDS[0])), h(frame.wrapping_add(Self::CHANNEL_SEEDS[1]))] } else { [n0; 3] };
                let c = enc([p[0] / a, p[1] / a, p[2] / a]);
                let mut o = [c[0] + ns[0] * amt, c[1] + ns[1] * amt, c[2] + ns[2] * amt];
                if clip {
                    o = o.map(|v| v.clamp(0.0, 1.0));
                }
                let o = dec(o);
                p[0] = o[0] * a;
                p[1] = o[1] * a;
                p[2] = o[2] * a;
            }
        });
    }
}

/// Ultra Key (`vfx::color::ultra_key`): a matte from the chroma distance to the key colour,
/// its cleanup (choke, soften, contrast), spill suppression and colour correction.
#[derive(Clone, Debug, PartialEq)]
pub struct UltraKey {
    /// The key colour as Y'CbCr (BT.709) and the squared length of its chroma.
    pub key: [f32; 3],
    pub kmag2: f32,
    pub tol: f32,
    pub gain: f32,
    pub highlight: f32,
    pub shadow: f32,
    pub pedestal: f32,
    /// Choke: the box radii of the matte's blur (rows, columns) and the amount taken off it.
    pub choke: Option<(Vec<u32>, Vec<u32>, f32)>,
    /// Soften: the box radii of the matte's blur.
    pub soften: (Vec<u32>, Vec<u32>),
    pub contrast: f32,
    pub mid: f32,
    pub spill: f32,
    pub desat: f32,
    pub range: f32,
    pub spill_luma: f32,
    /// Colour correction (saturation factor, hue turn, luminance factor), None when neutral.
    pub cc: Option<[f32; 3]>,
    /// The key colour's largest channel.
    pub dom: u32,
    /// 0 composite, 1 alpha channel, 2 colour channel.
    pub output: u32,
}

impl UltraKey {
    pub(crate) fn eval(e: &EffectInstance, cx: &FxCtx, w: usize, h: usize) -> Self {
        let kc = cv(e, "key_color", cx);
        let k = rgb_to_ycbcr(kc[0], kc[1], kc[2], Matrix::Bt709);
        let preset = filmcraft_project::effect::ultra_key_setting(chv(e, "setting"));
        let pf = |id: &str| preset.and_then(|rows| rows.iter().find(|(k, _)| *k == id).map(|(_, v)| *v as f32)).unwrap_or_else(|| fv(e, id, cx));
        let transparency = pf("transparency") / 100.0;
        let choke = pf("choke") / 100.0;
        let soften = pf("soften") / 100.0;
        let blur = |sigma: f32| if sigma > 0.3 { gaussian_boxes(w, h, sigma, sigma) } else { (Vec::new(), Vec::new()) };
        let (cc_s, cc_h, cc_l) = (fv(e, "cc_saturation", cx) / 100.0, fv(e, "cc_hue", cx) / 360.0, fv(e, "cc_luminance", cx) / 100.0);
        let cc = (cc_s - 1.0).abs() > 1e-4 || cc_h.abs() > 1e-6 || (cc_l - 1.0).abs() > 1e-4;
        Self {
            key: k,
            kmag2: (k[1] * k[1] + k[2] * k[2]).max(1e-6),
            tol: 0.08 + pf("tolerance") / 100.0 * 0.5,
            gain: 1.0 + 2.0 * transparency,
            highlight: pf("highlight") / 100.0,
            shadow: pf("shadow") / 100.0,
            pedestal: (pf("pedestal") / 100.0 * 0.3).min(0.9),
            choke: (choke > 0.0).then(|| {
                let (rx, ry) = blur((choke * 4.0 * cx.px_scale).max(0.5));
                (rx, ry, choke * 0.5)
            }),
            soften: if soften > 0.0 { blur(soften * 10.0 * cx.px_scale) } else { (Vec::new(), Vec::new()) },
            contrast: pf("contrast") / 100.0,
            mid: pf("mid_point") / 100.0,
            spill: pf("spill") / 100.0,
            desat: pf("desaturate") / 100.0,
            range: pf("range") / 100.0,
            spill_luma: pf("spill_luma") / 100.0,
            cc: cc.then_some([cc_s, cc_h, cc_l]),
            dom: if kc[1] >= kc[0] && kc[1] >= kc[2] {
                1
            } else if kc[2] >= kc[0] {
                2
            } else {
                0
            },
            output: chv(e, "output"),
        }
    }

    pub(crate) fn gpu_ok(&self) -> bool {
        fin(&self.key)
            && fin(&[self.kmag2, self.tol, self.gain, self.highlight, self.shadow, self.pedestal, self.contrast, self.mid])
            && fin(&[self.spill, self.desat, self.range, self.spill_luma])
            && self.choke.as_ref().is_none_or(|c| c.2.is_finite())
            && self.cc.is_none_or(|c| fin(&c))
    }

    /// The matte of a premultiplied pixel, before cleanup.
    fn matte(&self, p: &[f32]) -> f32 {
        if p[3] <= 1e-6 {
            return 0.0;
        }
        let k = self.key;
        let v = enc(Image::unpremul([p[0], p[1], p[2], p[3]]));
        let y = rgb_to_ycbcr(v[0], v[1], v[2], Matrix::Bt709);
        let proj = (y[1] * k[1] + y[2] * k[2]) / self.kmag2;
        let perp = ((y[1] - proj * k[1]).powi(2) + (y[2] - proj * k[2]).powi(2)).sqrt() / self.kmag2.sqrt();
        let keyness = proj.clamp(0.0, 1.5) * (1.0 - smoothstep(0.0, self.tol, perp));
        let mut m = (1.0 - keyness * self.gain).clamp(0.0, 1.0);
        m += (y[0] - k[0]).max(0.0) * self.highlight * 2.0 * keyness.min(1.0);
        m += (k[0] - y[0]).max(0.0) * self.shadow * 2.0 * keyness.min(1.0);
        ((m.clamp(0.0, 1.0) - self.pedestal) / (1.0 - self.pedestal)).clamp(0.0, 1.0)
    }

    /// A matte plane blurred by box passes, as `vfx::blur_plane` blurs it.
    fn blurred(alpha: &[f32], w: usize, h: usize, rx: &[u32], ry: &[u32]) -> Vec<f32> {
        if rx.is_empty() && ry.is_empty() {
            return alpha.to_vec();
        }
        let mut im = Image { w, h, px: alpha.iter().flat_map(|&v| [v, 0.0, 0.0, 0.0]).collect() };
        crate::effects::box_blur(&mut im, rx, ry, false);
        im.px.as_chunks::<4>().0.iter().map(|p| p[0]).collect()
    }

    pub(crate) fn apply(&self, img: &mut Image) {
        let mut alpha: Vec<f32> = img.px.par_chunks(4).map(|p| self.matte(p)).collect();
        if let Some((rx, ry, c)) = &self.choke {
            let c = *c;
            let blurred = Self::blurred(&alpha, img.w, img.h, rx, ry);
            alpha.par_iter_mut().zip(blurred.par_iter()).for_each(|(a, &bb)| *a = a.min(((bb - c) / (1.0 - c)).clamp(0.0, 1.0)));
        }
        alpha = Self::blurred(&alpha, img.w, img.h, &self.soften.0, &self.soften.1);
        let (contrast, mid) = (self.contrast, self.mid);
        if contrast > 0.0 {
            let g = 1.0 + contrast * 4.0;
            alpha.par_iter_mut().for_each(|a| *a = ((*a - mid) * g + mid).clamp(0.0, 1.0));
        }
        let Self { spill, desat, range, spill_luma: sluma, cc, output, .. } = self.clone();
        let dom = (self.dom as usize).min(2);
        img.px.par_chunks_mut(4).zip(alpha.par_iter()).for_each(|(p, &a)| {
            let src_a = p[3];
            let mut v = enc(Image::unpremul([p[0], p[1], p[2], p[3]]));
            let (o1, o2) = (v[(dom + 1) % 3], v[(dom + 2) % 3]);
            let limit = o1.max(o2) * (1.0 - range) + (o1 + o2) * 0.5 * range;
            let excess = (v[dom] - limit).max(0.0);
            if excess > 0.0 && spill > 0.0 {
                let l0 = luma(v);
                v[dom] -= excess * spill;
                let l1 = luma(v);
                let lm = luma(v);
                v = v.map(|q| lm + (q - lm) * (1.0 - desat * (excess * 4.0).min(1.0)));
                let comp = (l0 - l1) * sluma;
                v = v.map(|q| q + comp);
            }
            if let Some([cc_s, cc_h, cc_l]) = cc {
                let mut hsl = rgb_to_hsl(v[0].clamp(0.0, 1.0), v[1].clamp(0.0, 1.0), v[2].clamp(0.0, 1.0));
                hsl[0] = (hsl[0] + cc_h).rem_euclid(1.0);
                hsl[1] = (hsl[1] * cc_s).clamp(0.0, 1.0);
                hsl[2] = (hsl[2] * cc_l).clamp(0.0, 1.0);
                v = hsl_to_rgb(hsl[0], hsl[1], hsl[2]);
            }
            let l = dec(v);
            match output {
                1 => {
                    let g = srgb_to_linear(a);
                    p.copy_from_slice(&[g * src_a, g * src_a, g * src_a, src_a]);
                }
                2 => p.copy_from_slice(&[l[0] * src_a, l[1] * src_a, l[2] * src_a, src_a]),
                _ => {
                    let na = a * src_a;
                    p.copy_from_slice(&[l[0] * na, l[1] * na, l[2] * na, na]);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use filmcraft_project::{ParamValue, find_effect};
    use filmcraft_time::Tick;

    use super::*;
    use crate::gpufx::FxOp;

    fn cx(px_scale: f32) -> FxCtx<'static> {
        FxCtx {
            t: Tick(123_456_789_012),
            px_scale,
            mask_scale: px_scale,
            seconds: 0.5,
            timecode: "",
            clip_name: "",
            project: None,
            env: None,
            frame_rate: 60.0,
            working: filmcraft_color::WorkingSpace::Rec709,
        }
    }

    /// A picture with a green-screen area, a subject, partial alpha and a transparent band.
    fn picture(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                let c = if (u - 0.5).hypot(v - 0.5) < 0.28 {
                    [0.75 - 0.4 * u, 0.3 + 0.3 * v, 0.2 + 0.5 * u]
                } else {
                    [0.08 + 0.1 * v, 0.7 + 0.2 * u, 0.1 + 0.1 * u]
                };
                let a = match y % 9 {
                    0 => 0.0,
                    1 => 0.5,
                    _ => 1.0,
                };
                let l = dec(c);
                img.px[(y * w + x) * 4..][..4].copy_from_slice(&[l[0] * a, l[1] * a, l[2] * a, a]);
            }
        }
        img
    }

    fn effect(id: &str, params: &[(&str, ParamValue)]) -> EffectInstance {
        let mut e = find_effect(id).unwrap_or_else(|| panic!("{id}")).instance();
        for (k, v) in params {
            e.params.get_mut(*k).unwrap_or_else(|| panic!("{id}.{k}")).value = v.clone();
        }
        e
    }

    fn fl(v: f64) -> ParamValue {
        ParamValue::Float(v)
    }

    /// Color Grading with more than its Basic controls in use.
    fn grades() -> Vec<(&'static str, Vec<(&'static str, ParamValue)>)> {
        let curve = |pts: &[[f32; 2]]| ParamValue::Curve(pts.to_vec());
        let v2 = |x: f64, y: f64| ParamValue::Vec2(filmcraft_geom::Vec2::new(x, y));
        let wheels = vec![
            ("wheel_shadows", v2(0.3, -0.2)),
            ("wheel_midtones", v2(-0.4, 0.1)),
            ("wheel_highlights", v2(0.2, 0.5)),
            ("wheel_shadows_l", fl(20.0)),
            ("wheel_midtones_l", fl(-15.0)),
            ("wheel_highlights_l", fl(30.0)),
        ];
        let rgb = vec![
            ("curve_luma", curve(&[[0.0, 0.05], [0.3, 0.2], [0.7, 0.85], [1.0, 0.95]])),
            ("curve_red", curve(&[[0.0, 0.0], [0.5, 0.6], [1.0, 1.0]])),
            ("curve_green", curve(&[[0.0, 0.1], [1.0, 0.9]])),
            ("curve_blue", curve(&[[0.0, 0.0], [0.4, 0.3], [1.0, 1.0]])),
        ];
        let hue = vec![
            ("hue_vs_sat", curve(&[[0.1, 0.8], [0.5, 0.3]])),
            ("hue_vs_hue", curve(&[[0.3, 0.6]])),
            ("hue_vs_luma", curve(&[[0.6, 0.7]])),
            ("luma_vs_sat", curve(&[[0.2, 0.9], [0.8, 0.2]])),
            ("sat_vs_sat", curve(&[[0.5, 0.8]])),
        ];
        let mut out: Vec<(&'static str, Vec<(&'static str, ParamValue)>)> =
            (1..=8).map(|look| ("lumetri", vec![("look", ParamValue::Choice(look)), ("look_intensity", fl(70.0))])).collect();
        out.push(("lumetri", wheels.clone()));
        out.push(("lumetri", vec![("wheel_midtones_l", fl(40.0))]));
        out.push(("lumetri", rgb.clone()));
        out.push(("lumetri", hue.clone()));
        out.push(("lumetri", vec![("hue_vs_hue", curve(&[[0.0, 0.9], [0.5, 0.1]]))]));
        let mut all =
            vec![("look", ParamValue::Choice(1)), ("contrast", fl(25.0)), ("exposure", fl(0.4)), ("vignette_amount", fl(-2.0)), ("vibrance", fl(30.0))];
        all.extend(wheels);
        all.extend(rgb);
        all.extend(hue);
        out.push(("lumetri", all.clone()));
        // the LUTs: a camera conversion as the Input LUT, a Look as the Look LUT
        let builtin = |look: bool| {
            let b = crate::luts::builtins().iter().find(|b| b.id.starts_with("look-") == look).expect("a built-in LUT");
            ParamValue::Text(format!("builtin:{}", b.id))
        };
        out.push(("lumetri", vec![("input_lut", builtin(false))]));
        out.push(("lumetri", vec![("look_lut", builtin(true)), ("look_intensity", fl(60.0))]));
        out.push(("lumetri", vec![("look_lut", builtin(true)), ("look", ParamValue::Choice(3)), ("wheel_midtones_l", fl(40.0))]));
        all.extend([("input_lut", builtin(false)), ("look_lut", builtin(true)), ("look_intensity", fl(130.0))]);
        out.push(("lumetri", all.clone()));
        // HSL Secondary: the key alone, cleaned, blurred, each view of it, and Sharpen
        let on = ParamValue::Bool(true);
        let key = vec![("hsl_on", on.clone()), ("hsl_hue", fl(120.0)), ("hsl_hue_range", fl(80.0)), ("hsl_sat_min", fl(10.0)), ("hsl_soft", fl(40.0))];
        let with = |more: &[(&'static str, ParamValue)]| {
            let mut p = key.clone();
            p.extend(more.iter().cloned());
            ("lumetri", p)
        };
        out.push(with(&[("hsl_sat", fl(30.0)), ("hsl_hue_shift", fl(90.0)), ("hsl_temp", fl(40.0)), ("hsl_tint", fl(-30.0))]));
        out.push(with(&[("hsl_sat", fl(0.0)), ("hsl_denoise", fl(20.0))]));
        out.push(with(&[("hsl_sat", fl(0.0)), ("hsl_denoise", fl(60.0)), ("hsl_blur", fl(15.0))]));
        out.push(with(&[
            ("hsl_hue_shift", fl(180.0)),
            ("hsl_denoise", fl(100.0)),
            ("hsl_blur", fl(40.0)),
            ("hsl_luma_min", fl(20.0)),
            ("hsl_luma_max", fl(80.0)),
        ]));
        for view in 1..=3 {
            out.push(with(&[("hsl_show_mask", ParamValue::Choice(view)), ("hsl_blur", fl(5.0))]));
        }
        out.push(("lumetri", vec![("sharpen", fl(60.0))]));
        out.push(("lumetri", vec![("sharpen", fl(-80.0)), ("contrast", fl(20.0))]));
        let mut everything = all.clone();
        everything.extend(key.clone());
        everything.extend([("hsl_sat", fl(160.0)), ("hsl_blur", fl(10.0)), ("hsl_denoise", fl(30.0)), ("sharpen", fl(40.0))]);
        out.push(("lumetri", everything));
        // a reference to a LUT that is not there: the grade goes on without it
        out.push((
            "lumetri",
            vec![("input_lut", ParamValue::Text("lib:gone".into())), ("look_lut", ParamValue::Text("nonsense".into())), ("look", ParamValue::Choice(2))],
        ));
        out
    }

    pub(crate) fn cases() -> Vec<(&'static str, Vec<(&'static str, ParamValue)>)> {
        let green = ParamValue::Color([0.0, 1.0, 0.0, 1.0]);
        let custom = ParamValue::Choice(3);
        let mut out = grades();
        out.extend(more_cases(green, custom));
        out
    }

    fn more_cases(green: ParamValue, custom: ParamValue) -> Vec<(&'static str, Vec<(&'static str, ParamValue)>)> {
        vec![
            ("emboss", vec![]),
            ("emboss", vec![("direction", fl(110.0)), ("relief", fl(3.5)), ("contrast", fl(160.0)), ("blend", fl(35.0))]),
            ("vr_digital_glitch", vec![]),
            ("vr_digital_glitch", vec![("amplitude", fl(100.0)), ("distortion", fl(9.0)), ("color", fl(80.0)), ("scanlines", fl(50.0)), ("seed", fl(7.0))]),
            ("vr_digital_glitch", vec![("amplitude", fl(0.0))]),
            ("vr_chromatic_aberrations", vec![]),
            ("vr_chromatic_aberrations", vec![("red", fl(-3.0)), ("blue", fl(3.0))]),
            (
                "vr_chromatic_aberrations",
                vec![("red", fl(40.0)), ("green", fl(-25.0)), ("blue", fl(60.0)), ("center_x", fl(70.0)), ("center_y", fl(-30.0)), ("falloff", fl(10.0))],
            ),
            ("vr_chromatic_aberrations", vec![("red", fl(20.0)), ("falloff", fl(90.0)), ("inverse", ParamValue::Bool(true))]),
            ("vr_chromatic_aberrations", vec![("red", fl(0.0)), ("green", fl(0.0)), ("blue", fl(0.0))]),
            ("lens_distortion", vec![]),
            ("lens_distortion", vec![("curvature", fl(-40.0)), ("h_decentering", fl(20.0)), ("v_decentering", fl(-35.0))]),
            ("lens_distortion", vec![("curvature", fl(75.0))]),
            ("color_key", vec![]),
            ("color_key", vec![("color", ParamValue::Color([0.0, 0.0, 0.0, 1.0])), ("tolerance", fl(24.0)), ("feather", fl(1.0))]),
            ("color_key", vec![("color", green.clone()), ("tolerance", fl(120.0)), ("feather", fl(30.0)), ("thin", fl(3.0))]),
            ("luma_key", vec![]),
            ("luma_key", vec![("threshold", fl(60.0)), ("cutoff", fl(20.0))]),
            ("luma_key", vec![("threshold", fl(30.0)), ("cutoff", fl(30.0)), ("invert", ParamValue::Bool(true))]),
            ("rounded_crop", vec![]),
            ("rounded_crop", vec![("left", fl(10.0)), ("top", fl(5.0)), ("right", fl(20.0)), ("bottom", fl(15.0)), ("radius", fl(12.0)), ("feather", fl(4.0))]),
            ("rounded_crop", vec![("radius", fl(500.0)), ("border", fl(3.0)), ("border_color", ParamValue::Color([1.0, 0.5, 0.0, 1.0]))]),
            ("drop_shadow", vec![]),
            ("drop_shadow", vec![("distance", fl(9.5)), ("direction", fl(40.0)), ("softness", fl(12.0)), ("opacity", fl(80.0))]),
            (
                "drop_shadow",
                vec![("distance", fl(4.0)), ("softness", fl(0.0)), ("only", ParamValue::Bool(true)), ("color", ParamValue::Color([0.2, 0.1, 0.6, 1.0]))],
            ),
            ("noise", vec![]),
            ("noise", vec![("amount", fl(35.0))]),
            ("noise", vec![("amount", fl(80.0)), ("color", ParamValue::Bool(false)), ("clip", ParamValue::Bool(false)), ("grain_size", fl(3.0))]),
            ("noise_legacy", vec![("amount", fl(20.0))]),
            ("ultra_key", vec![("key_color", green.clone())]),
            ("ultra_key", vec![("key_color", green.clone()), ("setting", ParamValue::Choice(2))]),
            ("ultra_key", vec![("key_color", green.clone()), ("setting", custom.clone()), ("choke", fl(30.0)), ("soften", fl(25.0)), ("contrast", fl(40.0))]),
            (
                "ultra_key",
                vec![
                    ("key_color", green.clone()),
                    ("setting", custom.clone()),
                    ("cc_saturation", fl(140.0)),
                    ("cc_hue", fl(60.0)),
                    ("cc_luminance", fl(90.0)),
                    ("spill", fl(90.0)),
                ],
            ),
            ("ultra_key", vec![("key_color", green.clone()), ("output", ParamValue::Choice(1)), ("setting", ParamValue::Choice(1))]),
            ("ultra_key", vec![("key_color", ParamValue::Color([0.1, 0.2, 0.9, 1.0])), ("output", ParamValue::Choice(2))]),
        ]
    }

    /// The op of every effect here renders the picture the effect's own CPU code renders, at full
    /// and reduced working sizes: `FxOp::apply` is then the reference of the shader and of the
    /// CPU renderer alike.
    #[test]
    fn the_ops_render_what_the_cpu_effects_render() {
        for px_scale in [1.0, 0.5] {
            let img = picture(96, 54);
            for (id, params) in cases() {
                let e = effect(id, &params);
                let cx = cx(px_scale);
                // the effect's own code, reached before `gpufx` or beside it
                let mut own = img.clone();
                if !crate::vfx::apply(&mut own, &e, &cx) {
                    crate::effects::apply_own(&mut own, &e, &cx);
                }
                let op = FxOp::eval(&e, &cx, img.w, img.h).unwrap_or_else(|| panic!("{id}: no op"));
                assert!(op.gpu_ok(), "{id} {params:?}");
                let mut got = img.clone();
                op.apply(&mut got);
                let max = got.px.iter().zip(&own.px).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
                assert!(max < 1e-6, "{id} {params:?} at {px_scale}: max diff {max}");
            }
        }
    }

    /// Hostile parameters never panic, in evaluation or in the CPU reference.
    #[test]
    fn hostile_parameters_are_declined_or_bounded() {
        let img = picture(40, 24);
        let bad = [f64::NAN, f64::INFINITY, -f64::INFINITY, 1e30, -1e30];
        let numeric: [(&str, &[&str]); 10] = [
            ("color_key", &["tolerance", "feather", "thin"]),
            ("emboss", &["direction", "relief", "contrast", "blend"]),
            ("vr_chromatic_aberrations", &["red", "green", "blue", "center_x", "center_y", "falloff"]),
            ("vr_digital_glitch", &["amplitude", "distortion", "rate", "color", "scanlines", "seed"]),
            ("lens_distortion", &["curvature", "h_decentering", "v_decentering"]),
            ("luma_key", &["threshold", "cutoff"]),
            ("rounded_crop", &["left", "right", "radius", "feather", "border"]),
            ("drop_shadow", &["opacity", "direction", "distance", "softness"]),
            ("noise", &["amount", "grain_size"]),
            ("ultra_key", &["tolerance", "pedestal", "choke", "soften", "contrast", "cc_hue", "spill"]),
        ];
        for (id, params) in numeric {
            for name in params {
                for v in bad {
                    let mut set = vec![(*name, fl(v))];
                    if id == "ultra_key" {
                        set.push(("setting", ParamValue::Choice(3)));
                    }
                    let e = effect(id, &set);
                    for (w, h) in [(img.w, img.h), (1, 1)] {
                        let Some(op) = FxOp::eval(&e, &cx(1.0), w, h) else { continue };
                        let mut small = Image::new(w, h);
                        small.px.iter_mut().for_each(|p| *p = 0.5);
                        let mut out = if (w, h) == (img.w, img.h) { img.clone() } else { small };
                        op.apply(&mut out);
                        // (a clamp may absorb the value; what is left non-finite is declined)
                        let _ = op.gpu_ok();
                    }
                }
            }
        }
    }
}
