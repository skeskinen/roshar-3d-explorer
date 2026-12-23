//! Deterministic, precision-safe 2D procedural noise, hashing, and Voronoi
//! utilities for Roshar world generation.
//!
//! All world-space coordinate flooring is performed in `f64`/`i64` so noise
//! stays completely jitter-free across the full 5,242 km continent down to
//! sub-metre LOD 12 detail.

use glam::DVec2;

/// SplitMix64 avalanche hash.
#[inline]
pub fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Hash a 2D integer grid coordinate with a seed into a well-mixed `u64`.
#[inline]
pub fn hash2(seed: u64, x: i64, y: i64) -> u64 {
    let mut h = seed ^ 0xA24B_AED4_963E_E407;
    h = splitmix64(h ^ (x as u64).wrapping_mul(0x9E37_79B1_85EB_CA87));
    splitmix64(h ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F))
}

/// Convert any `u64` hash to `f32` in `[0.0, 1.0)`.
#[inline]
pub fn u64_to_f32(h: u64) -> f32 {
    ((h >> 40) as u32) as f32 * (1.0 / 16_777_216.0)
}

#[inline]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline(always)]
fn floor_index(v: f64) -> i64 {
    let i = v as i64;
    i - ((i as f64) > v) as i64
}

/// Integer cell and offset within it. `f64::floor` is a library call on baseline x86-64 and this
/// runs about a hundred times per sample.
#[inline(always)]
pub(crate) fn cell_of(p: DVec2) -> (i64, i64, f32, f32) {
    let (x, y) = (floor_index(p.x), floor_index(p.y));
    (x, y, (p.x - x as f64) as f32, (p.y - y as f64) as f32)
}

const S: f32 = std::f32::consts::SQRT_2;
const G: [(f32, f32); 8] = [
    (1.0, 1.0),
    (-1.0, 1.0),
    (1.0, -1.0),
    (-1.0, -1.0),
    (S, 0.0),
    (-S, 0.0),
    (0.0, S),
    (0.0, -S),
];

/// 2D gradient noise returning values roughly in `[-1.0, 1.0]`.
#[inline]
pub fn grad_noise2(seed: u64, p: DVec2) -> f32 {
    let (ix, iy, fx, fy) = cell_of(p);

    let u = fade(fx);
    let v = fade(fy);

    let g00 = grad_dot(hash2(seed, ix, iy), fx, fy);
    let g10 = grad_dot(hash2(seed, ix + 1, iy), fx - 1.0, fy);
    let g01 = grad_dot(hash2(seed, ix, iy + 1), fx, fy - 1.0);
    let g11 = grad_dot(hash2(seed, ix + 1, iy + 1), fx - 1.0, fy - 1.0);

    let nx0 = g00 + (g10 - g00) * u;
    let nx1 = g01 + (g11 - g01) * u;
    (nx0 + (nx1 - nx0) * v) * std::f32::consts::SQRT_2
}

#[inline]
fn grad_dot(h: u64, dx: f32, dy: f32) -> f32 {
    let (x, y) = G[(h & 7) as usize];
    x * dx + y * dy
}

/// `grad_noise2(seed, DVec2::new(x, y) * inv)` over the lattice `xs` x `ys` (row-major into `out`),
/// bit-identical to the point version. `xs` must be ascending: samples sharing a noise cell are
/// evaluated as one run, so corner hashes are computed once per run instead of once per sample.
pub fn grad_noise2_grid(seed: u64, xs: &[f64], ys: &[f64], inv: f64, out: &mut [f32]) {
    let n = xs.len();
    assert_eq!(out.len(), n * ys.len());
    let mut fx = Vec::with_capacity(n);
    let mut fu = Vec::with_capacity(n);
    let mut runs: Vec<(i64, usize, usize)> = Vec::new();
    for (i, &x) in xs.iter().enumerate() {
        let p = x * inv;
        let ix = floor_index(p);
        let f = (p - ix as f64) as f32;
        fx.push(f);
        fu.push(fade(f));
        match runs.last_mut() {
            Some(r) if r.0 == ix => r.2 = i + 1,
            _ => runs.push((ix, i, i + 1)),
        }
    }
    let mut corners: Vec<[(f32, f32); 4]> = Vec::with_capacity(runs.len());
    let mut last_iy = None;
    for (&y, row) in ys.iter().zip(out.chunks_exact_mut(n)) {
        let p = y * inv;
        let iy = floor_index(p);
        let fy = (p - iy as f64) as f32;
        let v = fade(fy);
        if last_iy != Some(iy) {
            last_iy = Some(iy);
            corners.clear();
            corners.extend(runs.iter().map(|r| {
                let g = |dx, dy| G[(hash2(seed, r.0 + dx, iy + dy) & 7) as usize];
                [g(0, 0), g(1, 0), g(0, 1), g(1, 1)]
            }));
        }
        for (r, g) in runs.iter().zip(&corners) {
            let (o, f, u) = (&mut row[r.1..r.2], &fx[r.1..r.2], &fu[r.1..r.2]);
            for ((o, &x), &u) in o.iter_mut().zip(f).zip(u) {
                let g00 = g[0].0 * x + g[0].1 * fy;
                let g10 = g[1].0 * (x - 1.0) + g[1].1 * fy;
                let g01 = g[2].0 * x + g[2].1 * (fy - 1.0);
                let g11 = g[3].0 * (x - 1.0) + g[3].1 * (fy - 1.0);
                let nx0 = g00 + (g10 - g00) * u;
                let nx1 = g01 + (g11 - g01) * u;
                *o = (nx0 + (nx1 - nx0) * v) * S;
            }
        }
    }
}

/// Multi-octave fractional Brownian motion in `[-1.0, 1.0]`.
pub fn fbm2(seed: u64, p: DVec2, octaves: u32, lacunarity: f64, gain: f32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 1.0f32;
    let mut norm = 0.0f32;
    let mut freq = 1.0f64;
    for i in 0..octaves {
        let s = seed.wrapping_add((i as u64).wrapping_mul(0x517C_C1B7_2722_0A95));
        sum += amp * grad_noise2(s, p * freq);
        norm += amp;
        amp *= gain;
        freq *= lacunarity;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

/// Ridged multi-octave noise in `[0.0, 1.0]` with sharp tectonic mountain crests.
pub fn ridged_fbm2(seed: u64, p: DVec2, octaves: u32, lacunarity: f64, gain: f32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 1.0f32;
    let mut norm = 0.0f32;
    let mut freq = 1.0f64;
    let mut weight = 1.0f32;
    for i in 0..octaves {
        let s = seed.wrapping_add((i as u64).wrapping_mul(0x94D0_49BB_1331_11EB));
        let mut n = 1.0 - grad_noise2(s, p * freq).abs().min(1.0);
        n = n * n * weight;
        weight = (n * 1.8).clamp(0.15, 1.0);
        sum += n * amp;
        norm += amp;
        amp *= gain;
        freq *= lacunarity;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

/// Minimum squared distance from point `p` to polyline segment `a..b`, plus
/// interpolation parameter `t in [0, 1]` along the segment.
#[inline]
pub fn point_segment_dist_sq(p: DVec2, a: DVec2, b: DVec2) -> (f64, f64) {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-9 {
        return ((p - a).length_squared(), 0.0);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    let proj = a + ab * t;
    ((p - proj).length_squared(), t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_noise_is_bit_identical_to_point_noise() {
        for (k, inv) in [1.0 / 14_000.0, 1.0 / 420.0, 1.0 / 6.5, 1.0 / 0.92]
            .into_iter()
            .enumerate()
        {
            for (step, ox) in [(0.5, 4_100_016.0), (3.0, -700.0), (512.0, 1_310_720.0)] {
                let xs: Vec<f64> = (0..33).map(|i| ox + i as f64 * step).collect();
                let ys: Vec<f64> = (0..20)
                    .map(|i| 1_744_832.0 + (i as f64 + 0.5) * step)
                    .collect();
                let mut out = vec![0.0; xs.len() * ys.len()];
                grad_noise2_grid(77 + k as u64, &xs, &ys, inv, &mut out);
                for (j, &y) in ys.iter().enumerate() {
                    for (i, &x) in xs.iter().enumerate() {
                        // `+ 0.0` folds -0.0 into 0.0, the only difference the callers' sums cannot see.
                        let a = grad_noise2(77 + k as u64, DVec2::new(x, y) * inv) + 0.0;
                        assert_eq!(a.to_bits(), (out[j * xs.len() + i] + 0.0).to_bits());
                    }
                }
            }
        }
    }
}
