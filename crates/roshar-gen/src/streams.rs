//! Rivers seen from so far away that they are narrower than a texel of the ground.
//!
//! Nearer, the channel is part of the terrain (`geology`). It fades out where a grid is too coarse for
//! it, and from there on the river is only a share of water in the colour of each texel it crosses.

use glam::{DVec2, Vec2};
use roshar_pack::WorldPack;

use crate::{land::land, noise::smoothstep};

/// A straight piece of a river.
pub(crate) struct Stretch {
    a: DVec2,
    b: DVec2,
    width: f32,
}

pub(crate) fn stretches(base: &crate::base_terrain::TerrainBase) -> Vec<Stretch> {
    let mut out = Vec::new();
    for l in base.river_lines() {
        for (p, w) in l.points.windows(2).zip(l.widths.windows(2)) {
            out.push(Stretch {
                a: p[0],
                b: p[1],
                width: 0.5 * (w[0] + w[1]),
            });
        }
    }
    out
}

/// How much of a channel of this width the terrain shows on a grid. Where it is only a little wider than a
/// cell it would come out as a row of ponds.
pub(crate) fn resolved(width: f32, cell_size_m: f32) -> f32 {
    1.0 - smoothstep(width * 0.35, width * 0.75, cell_size_m)
}

/// Share of each texel of a square of `side x side` that lies under rivers which the terrain of this
/// grid does not show. `None` where there are none.
pub fn unresolved_rivers(
    world: &WorldPack,
    min: DVec2,
    texel: f64,
    side: usize,
) -> Option<Vec<f32>> {
    let max = min + side as f64 * texel;
    let mut out: Option<Vec<f32>> = None;
    for s in land(world).streams() {
        let (lo, hi) = (s.a.min(s.b) - texel, s.a.max(s.b) + texel);
        let apart = hi.cmplt(min).any() || lo.cmpgt(max).any();
        // It is water where at least 0.45 of it is resolved.
        let hidden = 1.0 - smoothstep(0.30, 0.45, resolved(s.width, texel as f32));
        if apart || hidden <= 0.0 {
            continue;
        }
        let out = out.get_or_insert_with(|| vec![0.0; side * side]);
        let (a, d) = ((s.a - min) / texel - 0.5, (s.b - s.a) / texel);
        let len = d.length();
        let n = (len * 2.0).ceil().max(1.0);
        let share = (s.width as f64 / texel * len / n) as f32 * hidden;
        for i in 0..n as usize {
            let p = a + d * ((i as f64 + 0.5) / n);
            splat(out, side, p, share);
        }
    }
    out
}

/// Add `share` at a place given in texels, spread over the four middles around it.
fn splat(out: &mut [f32], side: usize, p: DVec2, share: f32) {
    for ((x, y), w) in corners(p) {
        if (0..side as i64).contains(&x) && (0..side as i64).contains(&y) {
            out[y as usize * side + x as usize] += w * share;
        }
    }
}

/// The four lattice points around `p`, and the weights that interpolate between them.
pub(crate) fn corners(p: DVec2) -> [((i64, i64), f32); 4] {
    let q = p.floor();
    let f: Vec2 = (p - q).as_vec2();
    let (x, y) = (q.x as i64, q.y as i64);
    [
        ((x, y), (1.0 - f.x) * (1.0 - f.y)),
        ((x + 1, y), f.x * (1.0 - f.y)),
        ((x, y + 1), (1.0 - f.x) * f.y),
        ((x + 1, y + 1), f.x * f.y),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_river_covers_as_much_ground_as_it_is_wide() {
        let mut out = vec![0.0; 64 * 64];
        let (a, d) = (DVec2::new(10.0, 12.0), DVec2::new(40.0, 30.0));
        for i in 0..100 {
            splat(&mut out, 64, a + d * ((i as f64 + 0.5) / 100.0), 0.1);
        }
        assert!((out.iter().sum::<f32>() - 10.0).abs() < 1e-3);
    }

    #[test]
    fn wide_channels_are_terrain_and_narrow_ones_paint() {
        assert_eq!(resolved(300.0, 64.0), 1.0);
        assert_eq!(resolved(300.0, 256.0), 0.0);
    }
}
