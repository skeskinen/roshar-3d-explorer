//! Lays the authored roads on the land.
//!
//! `world.toml` lists the places a road passes; between them the road looks for gentle ground,
//! first on a coarse grid that finds passes and valleys, then on a fine one along that route.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use glam::DVec2;
use rayon::prelude::*;
use roshar_pack::RoadSpline;

use crate::land::Land;

const COARSE_M: f64 = 1_280.0;
const FINE_M: f64 = 200.0;
/// The fine route stays this close to the coarse one.
const CORRIDOR_M: f64 = 2_600.0;
/// Bends smaller than this are smoothed away.
const TOLERANCE_M: f64 = 22.0;

pub(crate) fn route_roads(land: &Land, roads: &[RoadSpline]) -> Vec<RoadSpline> {
    if land.base().is_none() {
        return roads.to_vec();
    }
    roads
        .par_iter()
        .map(|r| {
            let legs: Vec<Vec<DVec2>> = r
                .points
                .par_windows(2)
                .map(|w| route_leg(land, w[0], w[1]))
                .collect();
            let mut points = vec![r.points[0]];
            for leg in legs {
                points.extend(&leg[1..]);
            }
            RoadSpline {
                points,
                ..r.clone()
            }
        })
        .collect()
}

fn route_leg(land: &Land, a: DVec2, b: DVec2) -> Vec<DVec2> {
    let straight = || vec![a, b];
    let Some(coarse) = search(land, a, b, COARSE_M, |_| true) else {
        return straight();
    };
    let mut near = std::collections::HashSet::new();
    let cell = |p: DVec2| {
        (
            (p.x / CORRIDOR_M).floor() as i64,
            (p.y / CORRIDOR_M).floor() as i64,
        )
    };
    for s in coarse.windows(2) {
        for k in 0..=2 {
            let c = cell(s[0].lerp(s[1], k as f64 * 0.5));
            near.extend((-1..=1).flat_map(|y| (-1..=1).map(move |x| (c.0 + x, c.1 + y))));
        }
    }
    let Some(fine) = search(land, a, b, FINE_M, |p| near.contains(&cell(p))) else {
        return coarse;
    };
    simplify(&smooth(&fine), TOLERANCE_M)
}

/// Ground as a road builder sees it.
#[derive(Clone, Copy)]
struct Ground {
    z: f32,
    /// Extra cost per metre: open water, river channels, chasms.
    toll: f32,
}

fn ground(land: &Land, p: DVec2, cell: f64) -> Ground {
    let Some(s) = land.sample(p, cell as f32 * 0.5) else {
        return Ground { z: 0.0, toll: 0.0 };
    };
    let t = s.terrain;
    let mut toll = 0.0;
    // A diagonal can span more than two cells. Leave room both for rounding
    // corners and for headlands and coves unresolved at the search spacing.
    let clearance = (2.5 * cell as f32).min(1_600.0);
    if s.shore_m < clearance {
        toll += 0.05 * (clearance - s.shore_m).min(2_000.0);
    }
    if t.river_m < t.river_width * 0.5 + cell as f32 * 0.5 {
        toll += 5.0 + 0.03 * t.river_width;
    }
    toll += t.chasm * 10.0;
    Ground { z: t.height, toll }
}

/// Cheapest path from `a` to `b` over a grid of spacing `d` (A*), both ends exact.
fn search(
    land: &Land,
    a: DVec2,
    b: DVec2,
    d: f64,
    open: impl Fn(DVec2) -> bool,
) -> Option<Vec<DVec2>> {
    const MOVES: [(i64, i64); 16] = [
        (1, 0),
        (0, 1),
        (-1, 0),
        (0, -1),
        (1, 1),
        (-1, 1),
        (-1, -1),
        (1, -1),
        (2, 1),
        (1, 2),
        (-1, 2),
        (-2, 1),
        (-2, -1),
        (-1, -2),
        (1, -2),
        (2, -1),
    ];
    let node = |p: DVec2| ((p.x / d).round() as i64, (p.y / d).round() as i64);
    let at = |n: (i64, i64)| DVec2::new(n.0 as f64, n.1 as f64) * d;
    let (start, goal) = (node(a), node(b));
    let reach = a.distance(b) * 0.75 + 60.0 * d;
    let mid = (a + b) * 0.5;

    let mut grounds: HashMap<(i64, i64), Ground> = HashMap::new();
    // Cost so far and predecessor.
    let mut best: HashMap<(i64, i64), (f32, (i64, i64))> = HashMap::from([(start, (0.0, start))]);
    let mut heap = BinaryHeap::from([(Reverse(0u64), start)]);
    let mut done = std::collections::HashSet::new();
    while let Some((_, n)) = heap.pop() {
        if n == goal {
            let mut path = vec![b];
            let mut n = best[&goal].1;
            while n != start {
                path.push(at(n));
                n = best[&n].1;
            }
            path.push(a);
            path.reverse();
            return Some(path);
        }
        if !done.insert(n) {
            continue;
        }
        let from = *grounds.entry(n).or_insert_with(|| ground(land, at(n), d));
        let cost = best[&n].0;
        for m in MOVES {
            let next = (n.0 + m.0, n.1 + m.1);
            let p = at(next);
            if done.contains(&next) || p.distance(mid) > reach || !open(p) {
                continue;
            }
            let to = *grounds.entry(next).or_insert_with(|| ground(land, p, d));
            let len = (((m.0 * m.0 + m.1 * m.1) as f64).sqrt() * d) as f32;
            let grade = (to.z - from.z).abs() / len;
            let steep = 1.0 + (grade / 0.05).powi(2) + 60.0 * (grade - 0.12).max(0.0);
            let c = cost + len * (steep + 0.5 * (from.toll + to.toll));
            if best.get(&next).is_none_or(|old| c < old.0) {
                best.insert(next, (c, n));
                heap.push((
                    Reverse(((c as f64 + p.distance(at(goal))) * 16.0) as u64),
                    next,
                ));
            }
        }
    }
    None
}

/// Round off grid corners; the ends stay.
fn smooth(pts: &[DVec2]) -> Vec<DVec2> {
    let mut p = pts.to_vec();
    for _ in 0..3 {
        let q = p.clone();
        for i in 1..p.len().saturating_sub(1) {
            p[i] = q[i] * 0.5 + (q[i - 1] + q[i + 1]) * 0.25;
        }
    }
    p
}

/// Douglas-Peucker.
fn simplify(pts: &[DVec2], tolerance: f64) -> Vec<DVec2> {
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0, pts.len() - 1)];
    while let Some((i, j)) = stack.pop() {
        let far = (i + 1..j)
            .map(|k| {
                (
                    crate::noise::point_segment_dist_sq(pts[k], pts[i], pts[j]).0,
                    k,
                )
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((d2, k)) = far
            && d2 > tolerance * tolerance
        {
            keep[k] = true;
            stack.extend([(i, k), (k, j)]);
        }
    }
    pts.iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_roads_stay_out_of_seas_and_lakes() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        let base = crate::land::land(&world).base().unwrap();
        for r in &world.roads {
            for pair in r.points.windows(2) {
                let n = (pair[0].distance(pair[1]) / 160.0).ceil().max(1.0) as usize;
                for i in 0..n {
                    let at = |t: f64| pair[0].lerp(pair[1], (i as f64 + t) / n as f64);
                    if base.sample(at(0.5), 40.0).shore_m > 600.0 {
                        continue;
                    }
                    // Check the final, smoothed polyline at walking scale.
                    // Bridges crossing river channels are allowed.
                    for k in 0..=16 {
                        let p = at(k as f64 / 16.0);
                        assert!(
                            base.sample(p, 0.5).shore_m > 0.0,
                            "{} in water at {p}",
                            r.name
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn simplify_keeps_the_shape() {
        let pts: Vec<DVec2> = (0..=100)
            .map(|i| DVec2::new(i as f64 * 50.0, (i as f64 * 0.1).sin() * 400.0))
            .collect();
        let s = simplify(&pts, 10.0);
        assert!(s.len() < 40 && s[0] == pts[0] && s.last() == pts.last());
        for p in &pts {
            let d2 = s
                .windows(2)
                .map(|w| crate::noise::point_segment_dist_sq(*p, w[0], w[1]).0)
                .fold(f64::MAX, f64::min);
            assert!(d2 <= 10.001f64.powi(2));
        }
    }
}
