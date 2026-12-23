//! Look for discontinuities in the walking-scale surface. A steep slope loses
//! most of its height difference as the sample spacing shrinks. A step does
//! not. Confirm it on three parallel transects, then check their alignment.

use glam::{DVec2, Vec2Swizzles};
use rayon::prelude::*;
use roshar_pack::{WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack};

use crate::{geology, habitation};

const DROP_M: f32 = 6.0;
const SPAN_M: f64 = 64.0;
// Even a 100 m cliff in the Plains still has a finite wall. At this
// spacing it loses the height difference, while a discontinuity keeps it.
pub const RESOLUTION_M: f64 = 0.02;

#[derive(Clone, Copy, Debug)]
pub struct TerrainDrop {
    /// Centre of a suspected straight edge in world metres.
    pub xy: DVec2,
    pub drop_m: f32,
    pub length_m: f64,
}

pub struct TerrainLint {
    pub transects: usize,
    pub samples: usize,
    /// Strongest first. Neighbouring hits on the same edge are combined.
    pub drops: Vec<TerrainDrop>,
}

#[derive(Clone, Copy)]
struct Transect {
    start: DVec2,
    step: DVec2,
    count: usize,
}

#[derive(Clone, Copy)]
struct Point {
    xy: DVec2,
    z: f32,
}

fn step_between(
    mut a: Point,
    mut b: Point,
    sample: &impl Fn(DVec2) -> Option<f32>,
) -> Option<(DVec2, f32)> {
    while a.xy.distance_squared(b.xy) > RESOLUTION_M * RESOLUTION_M {
        if (b.z - a.z).abs() < DROP_M {
            return None;
        }
        let xy = (a.xy + b.xy) * 0.5;
        let mid = Point { xy, z: sample(xy)? };
        if (mid.z - a.z).abs() > (b.z - mid.z).abs() {
            b = mid;
        } else {
            a = mid;
        }
    }
    let dz = b.z - a.z;
    (dz.abs() >= DROP_M).then_some(((a.xy + b.xy) * 0.5, dz))
}

fn confirm(
    xy: DVec2,
    dz: f32,
    dir: DVec2,
    sample: &impl Fn(DVec2) -> Option<f32>,
) -> Option<TerrainDrop> {
    let line = |offset: f64| {
        let c = xy + dir.perp() * offset;
        let point = |p| {
            Some(Point {
                xy: p,
                z: sample(p)?,
            })
        };
        let (p, h) = step_between(point(c - dir * SPAN_M)?, point(c + dir * SPAN_M)?, sample)?;
        (h * dz > 0.0).then_some(p)
    };
    let a = line(-SPAN_M * 0.5)?;
    let b = line(SPAN_M * 0.5)?;
    if ((a + b) * 0.5).distance(xy) > 3.0 {
        return None;
    }
    Some(TerrainDrop {
        xy,
        drop_m: dz.abs(),
        length_m: a.distance(b),
    })
}

fn crossing(
    a: Option<Point>,
    b: Option<Point>,
    dir: DVec2,
    sample: &impl Fn(DVec2) -> Option<f32>,
) -> Option<TerrainDrop> {
    let (a, b) = (a?, b?);
    if (a.z - b.z).abs() < DROP_M {
        return None;
    }
    let (xy, dz) = step_between(a, b, sample)?;
    confirm(xy, dz, dir, sample)
}

fn scan(line: &Transect, sample: impl Fn(DVec2) -> Option<f32>) -> Vec<TerrainDrop> {
    let mut found = Vec::new();
    let mut previous = None;
    let dir = line.step.normalize();
    for i in 0..=line.count {
        let xy = line.start + line.step * i as f64;
        let current = sample(xy).map(|z| Point { xy, z });
        if let Some(drop) = crossing(previous, current, dir, &sample) {
            found.push(drop);
        }
        previous = current;
    }
    found
}

// Share each ground query between the two axes and keep only one row.
// Neighbouring blocks include their common edge, so no crossing is lost.
fn scan_square(
    origin: DVec2,
    step: f64,
    n: usize,
    sample: impl Fn(DVec2) -> Option<f32>,
) -> Vec<TerrainDrop> {
    let mut found = Vec::new();
    let mut row = vec![None; n + 1];
    for y in 0..=n {
        let mut left = None;
        for (x, above) in row.iter_mut().enumerate() {
            let xy = origin + DVec2::new(x as f64, y as f64) * step;
            let current = sample(xy).map(|z| Point { xy, z });
            for (prev, dir) in [(left, DVec2::X), (*above, DVec2::Y)] {
                if let Some(drop) = crossing(prev, current, dir, &sample) {
                    found.push(drop);
                }
            }
            left = current;
            *above = current;
        }
    }
    found
}

// Cross each valley at intervals along its course. Also sample the interior
// of each 16 km square and the vicinity of authored places, in both axes.
fn world_lines(world: &WorldPack) -> Vec<Transect> {
    let mut lines = Vec::new();
    for r in &world.rivers {
        for (i, pair) in r.points.windows(2).enumerate() {
            let d = pair[1] - pair[0];
            if d.length_squared() < 1.0 {
                continue;
            }
            let n = (d.length() / 3_000.0).ceil() as usize;
            for k in 0..n {
                let t = (k as f64 + 0.5) / n as f64;
                let p = pair[0] + d * t;
                let r0 = r.widths_m[i] as f64;
                let half = (r0 + (r.widths_m[i + 1] as f64 - r0) * t) * 0.5;
                for normal in [d.perp().normalize(), -d.perp().normalize()] {
                    lines.push(Transect {
                        start: p + normal * (half + 10.0),
                        step: normal * 64.0,
                        count: 18,
                    });
                }
            }
        }
    }
    // A single line through a town or an inlet can miss a bad contour.
    // Sample out to 5 km both ways, at 512 m lateral intervals.
    let mut places = world.settlements.iter().map(|s| s.pos).collect::<Vec<_>>();
    for spot in &world.spots {
        if !places.contains(&spot.center) {
            places.push(spot.center);
        }
    }
    if let Some(base) = crate::land::land(world).base() {
        places.extend(base.uncertain_shores());
    }
    for p in places {
        for offset in -10..=10 {
            for axis in [DVec2::X, DVec2::Y] {
                lines.push(Transect {
                    start: p - axis * 5120.0 + axis.yx() * (offset as f64 * 512.0),
                    step: axis * 64.0,
                    count: 160,
                });
            }
        }
    }
    let mut cross = |p: DVec2| {
        for axis in [DVec2::X, DVec2::Y] {
            lines.push(Transect {
                start: p - axis * 512.0,
                step: axis * 64.0,
                count: 16,
            });
        }
    };
    // Give the Shattered Plains a denser grid. This also covers
    // junctions away from the roads and authored plateaus.
    let radius = world.terrain.shattered_radius_km * 1_000.0;
    let centre = world.terrain.shattered_center;
    if let Some(base) = crate::land::land(world).base() {
        let n = (radius * 1.35 / 4_096.0).ceil() as i32;
        for y in -n..=n {
            for x in -n..=n {
                let p = centre + DVec2::new(x as f64, y as f64) * 4_096.0;
                if base.chasms.inside(p) > 0.0 {
                    cross(p);
                }
            }
        }
    }
    const GRID: f64 = 16_384.0;
    for y in 0..(WORLD_HEIGHT_M / GRID) as i64 {
        for x in 0..(WORLD_WIDTH_M / GRID) as i64 {
            let seed = crate::noise::hash2(world.seed, x, y);
            let unit = |v: u64| 0.1 + (v & 65535) as f64 * (0.8 / 65536.0);
            let p = DVec2::new(x as f64 + unit(seed), y as f64 + unit(seed >> 16)) * GRID;
            if world.sample_macro_height(p) > 0.0 {
                cross(p);
            }
        }
    }
    lines
}

// Include both endpoints of the confirmation probes in the bounds.
fn sampler<'a>(
    world: &'a WorldPack,
    start: DVec2,
    end: DVec2,
    count: &'a std::cell::Cell<usize>,
) -> impl Fn(DVec2) -> Option<f32> + 'a {
    let min = start.min(end) - 2.0 * SPAN_M;
    let max = start.max(end) + 2.0 * SPAN_M;
    let anchors = geology::filter_warp_anchors(world, min, max);
    let spots = world
        .spots
        .iter()
        .filter(|s| {
            s.flatten.iter().any(|f| {
                let p = s.center + f.center.as_dvec2();
                p.distance(p.clamp(min, max)) <= f.reach_m() as f64
            })
        })
        .collect::<Vec<_>>();
    move |xy| {
        count.set(count.get() + 1);
        let g = geology::geo_sample_fast(world, xy, &anchors);
        // A water surface is a separate interface from the bed.
        (!g.is_water)
            .then(|| habitation::flattened_height(xy, g.height, spots.iter().copied(), |_| {}))
    }
}

/// Sample representative locations across the world, or examine a square
/// specified by its centre and half-width in metres. The local scan runs
/// both east-west and north-south lines at most 32 m apart.
pub fn lint_terrain(world: &WorldPack, area: Option<(DVec2, f64)>) -> TerrainLint {
    if let Some((centre, r)) = area {
        let n = (r * 2.0 / 32.0).ceil().max(1.0) as usize;
        let step = r * 2.0 / n as f64;
        let count = std::cell::Cell::new(0);
        let sample = sampler(world, centre - r, centre + r, &count);
        let drops = scan_square(centre - r, step, n, sample);
        return report(2 * (n + 1), count.get(), drops);
    }
    let lines = world_lines(world);
    let (samples, drops) = lines
        .par_iter()
        .map(|line| {
            let count = std::cell::Cell::new(0);
            let end = line.start + line.step * line.count as f64;
            let drops = scan(line, sampler(world, line.start, end, &count));
            (count.get(), drops)
        })
        .reduce(Default::default, combine);
    report(lines.len(), samples, drops)
}

/// Slower world-wide survey at 256 m intervals. Uses walking-scale
/// heights even though the initial probes are hundreds of metres apart.
pub fn lint_grid(world: &WorldPack) -> TerrainLint {
    const BLOCK: f64 = 16_384.0;
    const N: usize = 64;
    let nx = (WORLD_WIDTH_M / BLOCK) as usize;
    let ny = (WORLD_HEIGHT_M / BLOCK) as usize;
    let (samples, drops) = (0..nx * ny)
        .into_par_iter()
        .map(|i| {
            let start = DVec2::new((i % nx) as f64, (i / nx) as f64) * BLOCK;
            let count = std::cell::Cell::new(0);
            let sample = sampler(world, start, start + BLOCK, &count);
            let drops = scan_square(start, BLOCK / N as f64, N, sample);
            (count.get(), drops)
        })
        .reduce(Default::default, combine);
    report(2 * (N + 1) * nx * ny, samples, drops)
}

fn combine(
    (n, mut a): (usize, Vec<TerrainDrop>),
    (m, b): (usize, Vec<TerrainDrop>),
) -> (usize, Vec<TerrainDrop>) {
    a.extend(b);
    (n + m, a)
}

fn report(transects: usize, samples: usize, mut drops: Vec<TerrainDrop>) -> TerrainLint {
    drops.sort_by(|a, b| {
        b.drop_m
            .total_cmp(&a.drop_m)
            .then(a.xy.x.total_cmp(&b.xy.x))
            .then(a.xy.y.total_cmp(&b.xy.y))
    });
    // Keep the strongest observation within 256 m. A widespread bug
    // can produce tens of thousands of hits across the river network.
    const R: f64 = 256.0;
    let mut bins = std::collections::HashMap::<(i32, i32), Vec<DVec2>>::new();
    let mut distinct = Vec::new();
    for d in drops {
        let v = (d.xy / R).floor().as_ivec2();
        let nearby = (v.x - 1..=v.x + 1).any(|x| {
            (v.y - 1..=v.y + 1).any(|y| {
                bins.get(&(x, y))
                    .is_some_and(|points| points.iter().any(|p| p.distance_squared(d.xy) <= R * R))
            })
        });
        if !nearby {
            bins.entry((v.x, v.y)).or_default().push(d.xy);
            distinct.push(d);
        }
    }
    TerrainLint {
        transects,
        samples,
        drops: distinct,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_valley_southeast_of_urithiru_has_no_river_step() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        // At this reach the height clamp used to end nearly 500 m from
        // the bank. Cross the former 38.6 m step and check the whole bend.
        let p = DVec2::new(2_534_927.6, 1_037_253.3);
        let q = p + DVec2::new(0.385, 0.319);
        let dz = (crate::sample_height(&world, p) - crate::sample_height(&world, q)).abs();
        assert!(dz < 1.0, "dry hillside jumps {dz} m at {p}");
        let report = lint_terrain(&world, Some((p, 1_500.0)));
        assert!(report.drops.is_empty(), "{:?}", report.drops);
    }

    #[test]
    fn square_probes_share_samples_and_find_steps_on_both_axes() {
        let calls = std::cell::Cell::new(0);
        let flat = scan_square(DVec2::ZERO, 256.0, 4, |_| {
            calls.set(calls.get() + 1);
            Some(1.0)
        });
        assert!(flat.is_empty());
        assert_eq!(calls.get(), 25);
        for axis in [DVec2::X, DVec2::Y] {
            let hits = scan_square(DVec2::ZERO, 256.0, 4, |p| {
                Some(if p.dot(axis) < 510.0 { 3.0 } else { 23.0 })
            });
            assert_eq!(hits.len(), 5);
            for h in hits {
                assert!((h.xy.dot(axis) - 510.0).abs() <= RESOLUTION_M);
                assert_eq!(h.drop_m, 20.0);
            }
        }
    }

    #[test]
    fn distinguishes_a_slanted_step_from_a_slope_or_isolated_spike() {
        let line = Transect {
            start: DVec2::new(-100.0, 0.0),
            step: DVec2::X * 32.0,
            count: 7,
        };
        let step = |p: DVec2| if p.x - p.y * 0.4 > 3.0 { 14.0 } else { 35.0 };
        let drops = scan(&line, |p| Some(step(p)));
        assert_eq!(drops.len(), 1);
        assert!((drops[0].xy.x - 3.0).abs() < 0.25);
        assert_eq!(drops[0].drop_m, 21.0);
        assert!(drops[0].length_m >= SPAN_M);
        assert!(scan(&line, |p| Some((p.x * 2.0) as f32)).is_empty());
        assert!(scan(&line, |p| Some((p.x * 60.0).clamp(-50.0, 50.0) as f32)).is_empty());
        assert!(
            scan(&line, |p| Some(if p.y.abs() < 10.0 {
                step(p)
            } else {
                0.0
            }))
            .is_empty()
        );
        assert!(scan(&line, |p| (p.x.abs() > 5.0).then(|| step(p))).is_empty());
    }
}
