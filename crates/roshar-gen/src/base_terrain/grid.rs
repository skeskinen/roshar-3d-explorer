//! Continental node grid and the few raster operators the solver and runtime share.

use glam::DVec2;
use rayon::prelude::*;
use roshar_pack::{WORLD_HEIGHT_M, WORLD_WIDTH_M};

/// Nodes at `(x * dx, y * dx)`, row 0 = south.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub w: usize,
    pub h: usize,
    pub dx: f64,
}

impl Grid {
    pub fn new(dx: f64) -> Self {
        Self {
            w: (WORLD_WIDTH_M / dx).ceil() as usize,
            h: (WORLD_HEIGHT_M / dx).ceil() as usize,
            dx,
        }
    }

    pub fn len(&self) -> usize {
        self.w * self.h
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn pos(&self, i: usize) -> DVec2 {
        DVec2::new((i % self.w) as f64, (i / self.w) as f64) * self.dx
    }

    /// Nearest node to a world position.
    pub fn node(&self, p: DVec2) -> usize {
        let x = (p.x / self.dx).round().clamp(0.0, self.w as f64 - 1.0) as usize;
        let y = (p.y / self.dx).round().clamp(0.0, self.h as f64 - 1.0) as usize;
        y * self.w + x
    }

    pub fn bilinear(&self, f: &[f32], p: DVec2) -> f32 {
        let gx = (p.x / self.dx).clamp(0.0, self.w as f64 - 1.001);
        let gy = (p.y / self.dx).clamp(0.0, self.h as f64 - 1.001);
        let (x, y) = (gx as usize, gy as usize);
        let (tx, ty) = ((gx - x as f64) as f32, (gy - y as f64) as f32);
        let i = y * self.w + x;
        let a = f[i] + (f[i + 1] - f[i]) * tx;
        let b = f[i + self.w] + (f[i + self.w + 1] - f[i + self.w]) * tx;
        a + (b - a) * ty
    }

    /// `bilinear` for four fields stored together.
    pub fn bilinear4(&self, f: &[[f32; 4]], p: DVec2) -> [f32; 4] {
        let gx = (p.x / self.dx).clamp(0.0, self.w as f64 - 1.001);
        let gy = (p.y / self.dx).clamp(0.0, self.h as f64 - 1.001);
        let (x, y) = (gx as usize, gy as usize);
        let (tx, ty) = ((gx - x as f64) as f32, (gy - y as f64) as f32);
        let (lo, hi) = (&f[y * self.w + x..][..2], &f[(y + 1) * self.w + x..][..2]);
        std::array::from_fn(|k| {
            let a = lo[0][k] + (lo[1][k] - lo[0][k]) * tx;
            let b = hi[0][k] + (hi[1][k] - hi[0][k]) * tx;
            a + (b - a) * ty
        })
    }

    /// Maximum over a square of half-size `radius_m`.
    pub fn max_filter(&self, f: &[f32], radius_m: f64) -> Vec<f32> {
        let r = (radius_m / self.dx).round() as usize;
        let mut a = f.to_vec();
        for (w, h) in [(self.w, self.h), (self.h, self.w)] {
            let mut o = vec![0.0f32; a.len()];
            o.par_chunks_mut(w).zip(a.par_chunks(w)).for_each(|(d, s)| {
                for (i, v) in d.iter_mut().enumerate() {
                    let near = &s[i.saturating_sub(r)..(i + r + 1).min(w)];
                    *v = near.iter().fold(f32::MIN, |a, b| a.max(*b));
                }
            });
            a = transpose(&o, w, h);
        }
        a
    }

    /// Near-Gaussian blur (three box passes per axis) that ignores nodes where `mask != 0`.
    pub fn blur(&self, f: &[f32], mask: &[u8], radius_m: f64) -> Vec<f32> {
        let r = ((radius_m / self.dx).round() as usize).max(1);
        let masked = mask.iter().any(|&v| v != 0);
        let mut num = f.to_vec();
        let den = if masked {
            let mut weights = vec![1.0; f.len()];
            for ((x, w), m) in num.iter_mut().zip(&mut weights).zip(mask) {
                if *m != 0 {
                    *x = 0.0;
                    *w = 0.0;
                }
            }
            blur_columns(&mut weights, self.w, self.h, r)
        } else {
            // In an unmasked raster all rows of weights are identical. After
            // the horizontal pass only the 3r columns at either edge differ.
            let mut row = vec![1.0; self.w];
            blur_rows(&mut row, self.w, r);
            let mut weights = Vec::new();
            for w in row.into_iter().take((3 * r + 1).min(self.w)) {
                weights.extend(std::iter::repeat_n(w, self.h));
            }
            blur_rows(&mut weights, self.h, r);
            weights
        };
        let mut columns = blur_columns(&mut num, self.w, self.h, r);
        columns
            .par_chunks_mut(self.h)
            .enumerate()
            .for_each(|(x, col)| {
                let i = if masked {
                    x
                } else {
                    x.min(self.w - 1 - x).min(3 * r)
                };
                for (v, &w) in col.iter_mut().zip(&den[i * self.h..]) {
                    *v = if w > 1e-3 { *v / w } else { 0.0 };
                }
            });
        transpose_into(&columns, &mut num, self.h, self.w);
        num
    }
}

fn blur_columns(a: &mut [f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    blur_rows(a, w, r);
    let mut columns = transpose(a, w, h);
    blur_rows(&mut columns, h, r);
    columns
}

// Keep each row and its three passes in cache. Scratch space is two rows
// per job instead of three full-size copies per axis.
fn blur_rows(a: &mut [f32], w: usize, r: usize) {
    a.par_chunks_mut(w * 16).for_each(|rows| {
        let (mut b, mut c) = (vec![0.0; w], vec![0.0; w]);
        for row in rows.chunks_mut(w) {
            box_line(row, &mut b, r);
            box_line(&b, &mut c, r);
            box_line(&c, row, r);
        }
    });
}

fn box_line(src: &[f32], dst: &mut [f32], r: usize) {
    let n = src.len();
    let mut s: f64 = src[..r.min(n)].iter().map(|v| *v as f64).sum();
    for i in 0..n {
        if i + r < n {
            s += src[i + r] as f64;
        }
        if i > r {
            s -= src[i - r - 1] as f64;
        }
        dst[i] = (s / (2 * r + 1) as f64) as f32;
    }
}

fn transpose(a: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut o = vec![0.0; w * h];
    transpose_into(a, &mut o, w, h);
    o
}

fn transpose_into(a: &[f32], out: &mut [f32], w: usize, h: usize) {
    // Read one cache line from each source row at a time.
    out.par_chunks_mut(16 * h)
        .enumerate()
        .for_each(|(block, cols)| {
            for (y, row) in a.chunks_exact(w).enumerate() {
                for (col, &v) in cols.chunks_exact_mut(h).zip(&row[block * 16..]) {
                    col[y] = v;
                }
            }
        });
}

/// Chamfer distance to the nearest non-land node, kilometres.
pub fn coast_distance_km(g: &Grid, sink: &[u8]) -> Vec<f32> {
    let mut d: Vec<f32> = sink
        .iter()
        .map(|s| if *s == 0 { 1e9 } else { 0.0 })
        .collect();
    let k = (g.dx * 1e-3) as f32;
    let diag = k * std::f32::consts::SQRT_2;
    // Scan the same four preceding neighbours in each direction. Water
    // nodes are already at their final distance and cost no lookups.
    for y in 0..g.h {
        let row = y * g.w;
        for x in 0..g.w {
            let i = row + x;
            if d[i] == 0.0 {
                continue;
            }
            let mut v = d[i];
            if x > 0 {
                v = v.min(d[i - 1] + k);
            }
            if y > 0 {
                let j = i - g.w;
                v = v.min(d[j] + k);
                if x > 0 {
                    v = v.min(d[j - 1] + diag);
                }
                if x + 1 < g.w {
                    v = v.min(d[j + 1] + diag);
                }
            }
            d[i] = v;
        }
    }
    for y in (0..g.h).rev() {
        let row = y * g.w;
        for x in (0..g.w).rev() {
            let i = row + x;
            if d[i] == 0.0 {
                continue;
            }
            let mut v = d[i];
            if x + 1 < g.w {
                v = v.min(d[i + 1] + k);
            }
            if y + 1 < g.h {
                let j = i + g.w;
                v = v.min(d[j] + k);
                if x + 1 < g.w {
                    v = v.min(d[j + 1] + diag);
                }
                if x > 0 {
                    v = v.min(d[j - 1] + diag);
                }
            }
            d[i] = v;
        }
    }
    d
}

/// Highstorm strength `0..1`: full on the east coast, spent by distance over land and by climbing
/// ranges. `z` may contain bathymetry.
pub fn storm_energy(g: &Grid, z: &[f32], sink: &[u8]) -> Vec<f32> {
    let hi: Vec<f32> = z.iter().map(|v| v.max(0.0)).collect();
    let none = vec![0u8; g.len()];
    let smooth = g.blur(&hi, &none, 20_000.0);
    let km = (g.dx * 1e-3) as f32;
    let mut out = vec![0.0f32; g.len()];
    out.par_chunks_mut(g.w).enumerate().for_each(|(y, row)| {
        let (mut carry, mut shadow) = (1.0f32, 1.0f32);
        for x in (0..g.w).rev() {
            let i = y * g.w + x;
            if sink[i] == 0 {
                carry *= (-km / 2_300.0).exp();
            } else {
                carry *= (-km / 9_000.0).exp();
            }
            if x + 1 < g.w {
                shadow *= (-(smooth[i] - smooth[i + 1]).max(0.0) / 2_300.0).exp();
            }
            shadow += (1.0 - shadow) * km / 600.0;
            let t = ((carry * shadow - 0.06) / 0.84).clamp(0.0, 1.0);
            // Weak storms leave no mark at all.
            row[x] = t * (t * 4.0).min(1.0);
        }
    });
    g.blur(&out, &none, 30_000.0)
}

/// Eastward horizon shelter `0..1` at node scale: 1 where higher ground stands close upwind.
pub fn upwind_shelter(g: &Grid, z: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0f32; g.len()];
    let reach = ((20_000.0 / g.dx) as usize).max(1);
    out.par_chunks_mut(g.w).enumerate().for_each(|(y, row)| {
        let line = &z[y * g.w..][..g.w];
        for x in 0..g.w {
            let mut a = 0.0f32;
            for d in 1..=reach.min(g.w - 1 - x) {
                a = a.max((line[x + d].max(0.0) - line[x].max(0.0)) / (d as f32 * g.dx as f32));
            }
            row[x] = crate::noise::smoothstep(0.012, 0.09, a);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_unmasked_blur_preserves_the_full_weight_grid_even_on_narrow_maps() {
        for (w, h) in [(1, 5), (11, 3), (6, 15), (35, 44)] {
            let g = Grid { w, h, dx: 1.0 };
            let field = (0..g.len())
                .map(|i| (i * 13 % 47) as f32)
                .collect::<Vec<_>>();
            for r in [1, 3, 10] {
                let mut x = field.clone();
                let a = blur_columns(&mut x, w, h, r);
                let b = blur_columns(&mut vec![1.0; g.len()], w, h, r);
                let expected: Vec<_> = a
                    .iter()
                    .zip(b)
                    .map(|(&v, k)| if k > 1e-3 { v / k } else { 0.0 })
                    .collect();
                assert_eq!(
                    g.blur(&field, &vec![0; g.len()], r as f64),
                    transpose(&expected, h, w)
                );
            }
        }
    }

    #[test]
    fn chamfer_distance_reaches_both_directions_and_edges() {
        let g = Grid {
            w: 17,
            h: 12,
            dx: 1_000.0,
        };
        let mut sinks = vec![0; g.len()];
        sinks[3 * g.w + 5] = 1;
        let d = coast_distance_km(&g, &sinks);
        for (i, &v) in d.iter().enumerate() {
            let dx = (i % g.w).abs_diff(5);
            let dy = (i / g.w).abs_diff(3);
            let want = dx.min(dy) as f32 * std::f32::consts::SQRT_2 + dx.abs_diff(dy) as f32;
            assert!((v - want).abs() < 1e-5);
        }
    }
}
