//! Finds ways for carts through the towns, between the houses that stand there.
//!
//! Streets are only what the blocks leave free, so nobody knows them as lines. The world build looks for them once,
//! on a raster of each town with everything that stands in it, and keeps them in the pack.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::{Vec2, Vec3};
use rayon::prelude::*;
use roshar_pack::{
    CityPlan, CivicKind, Era, RoadSpline, Shape, Solid, WorldPack, polygon_distance,
};

use crate::city::NEAR;
use crate::objects::architecture;

/// Side of a cell of the raster.
const CELL_M: f32 = 1.0;
/// The ground is looked up on a coarser one.
const LEVEL: usize = 6;
/// Carts come from this far outside the wall.
const OUTSIDE_M: f32 = 42.0;
/// From the middle of the way to the nearest wall, at least. A pair of carts needs it.
const ROOM_M: f32 = 2.2;
/// A cart can turn round where there is this much.
const TURN_M: f32 = 5.0;
/// More than this makes no street better.
const WIDE_M: f32 = 6.0;
/// Outside, nobody goes farther than this from a gate.
const AT_GATE_M: f32 = 65.0;
/// Ways that lead nowhere in particular are no longer than this.
const LONGEST_M: f32 = 900.0;
/// Rise over run that a beast pulls a cart up.
const STEEP: f32 = 0.22;
/// A beast with its cart passes below what is higher.
const TALL_M: f32 = 2.7;

/// The ways of all towns with a wall, each named after its town and as wide as its narrowest place.
pub(crate) fn find(world: &WorldPack) -> Vec<RoadSpline> {
    // Some houses only stood before a fire.
    let world = &world.with_era(Era {
        unburnt: Era::ALL_UNBURNT,
        ..world.era
    });
    let walled = (world.cities.par_iter()).filter(|c| c.wall.len() > 2);
    let all: Vec<Vec<RoadSpline>> = walled
        .map(|c| Town::new(world, c).map_or(Vec::new(), |t| t.ways(world)))
        .collect();
    all.into_iter().flatten().collect()
}

struct Town<'a> {
    plan: &'a CityPlan,
    /// South-western corner, from the centre.
    min: Vec2,
    cols: usize,
    rows: usize,
    /// Metres to the nearest thing in the way, 0 in it.
    room: Vec<f32>,
}

impl<'a> Town<'a> {
    fn new(world: &WorldPack, plan: &'a CityPlan) -> Option<Self> {
        let pad = Vec2::splat(OUTSIDE_M + 20.0);
        let min = plan.wall.iter().copied().reduce(Vec2::min)? - pad;
        let size = plan.wall.iter().copied().reduce(Vec2::max)? + pad - min;
        let cells = (size / CELL_M).ceil().as_uvec2();
        let (cols, rows) = (cells.x as usize, cells.y as usize);
        let middle =
            |i: usize| min + (Vec2::new((i % cols) as f32, (i / cols) as f32) + 0.5) * CELL_M;

        let (n, m) = (cols / LEVEL + 2, rows / LEVEL + 2);
        let step = CELL_M * LEVEL as f32;
        let at = |i: usize| min + Vec2::new((i % n) as f32, (i / n) as f32) * step;
        let near = |p: Vec2| polygon_distance(&plan.wall, p) < OUTSIDE_M + 2.0 * step;
        let heights: Vec<f32> = (0..n * m)
            .into_par_iter()
            .map(|i| {
                let dry =
                    near(at(i)).then(|| crate::dry_ground(world, plan.center + at(i).as_dvec2()));
                dry.flatten().unwrap_or(f32::NAN)
            })
            .collect();
        // Height and slope.
        let ground = |p: Vec2| {
            let q =
                ((p - min) / step).clamp(Vec2::ZERO, Vec2::new(n as f32 - 1.01, m as f32 - 1.01));
            let (i, t) = (q.as_uvec2(), q.fract());
            let i = i.x as usize + n * i.y as usize;
            let [a, b, c, d] = [i, i + 1, i + n, i + n + 1].map(|i| heights[i]);
            let z = (a + (b - a) * t.x) * (1.0 - t.y) + (c + (d - c) * t.x) * t.y;
            let steep = Vec2::new(b - a + d - c, c - a + d - b).length() * 0.5 / step;
            (z, steep)
        };
        let outside = |p: Vec2| polygon_distance(&plan.wall, p);
        let at_gate = |p: Vec2| plan.gates.iter().any(|g| g.distance(p) < AT_GATE_M);
        let mut room = vec![0.0f32; cols * rows];
        let mut level = vec![0.0f32; cols * rows];
        for (i, room) in room.iter_mut().enumerate() {
            let (z, steep) = ground(middle(i));
            level[i] = z;
            let open = z.is_finite() && steep < STEEP;
            if open && (outside(middle(i)) < 0.0 || at_gate(middle(i))) {
                *room = f32::MAX;
            }
        }
        let corner = plan.center + min.as_dvec2();
        // What stands close to the walls (`city::fronts`) is nearer to them than carts come. Long steps are not.
        let by_wall = |s: &Solid| s.min_lod >= NEAR && s.half.y < 0.5;
        let solids = architecture(world, corner, size.max_element() as f64);
        for s in solids.into_iter().filter(|s| !by_wall(s)) {
            block(&mut room, &level, cols, &s);
        }
        spread(&mut room, cols);
        Some(Self {
            plan,
            min,
            cols,
            rows,
            room,
        })
    }

    fn cell(&self, p: Vec2) -> Option<usize> {
        let q = ((p - self.min) / CELL_M).floor();
        let inside =
            q.min_element() >= 0.0 && (q.x as usize) < self.cols && (q.y as usize) < self.rows;
        inside.then(|| q.x as usize + self.cols * q.y as usize)
    }

    fn middle(&self, i: usize) -> Vec2 {
        self.min + (Vec2::new((i % self.cols) as f32, (i / self.cols) as f32) + 0.5) * CELL_M
    }

    /// The place with this much room that is nearest to `p`, within `far`.
    fn open_near(&self, p: Vec2, far: f32, room: f32) -> Option<usize> {
        let n = (far / CELL_M) as i32;
        let around = (-n..=n).flat_map(|k| (-n..=n).map(move |l| Vec2::new(k as f32, l as f32)));
        (around.filter_map(|d| self.cell(p + d * CELL_M)))
            .filter(|i| self.room[*i] > room && self.middle(*i).distance(p) < far)
            .min_by(|a, b| {
                let far = |i: usize| self.middle(i).distance(p);
                far(*a).total_cmp(&far(*b))
            })
    }

    /// Where carts come in: along the roads, and before gates that have none.
    fn doors(&self, world: &WorldPack) -> Vec<usize> {
        let wall = |p: Vec2| polygon_distance(&self.plan.wall, p) - OUTSIDE_M;
        let mut at: Vec<Vec2> = Vec::new();
        for w in world.roads.iter().flat_map(|r| r.points.windows(2)) {
            let [a, b] = [w[0], w[1]].map(|p| (p - self.plan.center).as_vec2());
            let steps = (a.distance(b) / 4.0).ceil().max(1.0);
            let near = |p: Vec2| p.clamp(self.min, -self.min).distance(p);
            if near(a).min(near(b)) > a.distance(b) + 500.0 {
                continue;
            }
            for k in 0..steps as i32 {
                let (p, q) = (
                    a.lerp(b, k as f32 / steps),
                    a.lerp(b, (k + 1) as f32 / steps),
                );
                if (wall(p) > 0.0) != (wall(q) > 0.0) {
                    at.push(p);
                }
            }
        }
        for g in &self.plan.gates {
            if at.iter().all(|p| p.distance(*g) > 160.0) {
                // Straight away from the wall.
                let away = |d: f32| {
                    let (dx, dy) = (Vec2::X * d, Vec2::Y * d);
                    Vec2::new(wall(*g + dx) - wall(*g - dx), wall(*g + dy) - wall(*g - dy))
                };
                at.push(*g + away(12.0).normalize_or(g.normalize_or_zero()) * (OUTSIDE_M - 4.0));
            }
        }
        let mut doors: Vec<usize> = at
            .iter()
            .filter_map(|p| self.open_near(*p, 24.0, ROOM_M + 0.8))
            .collect();
        doors.sort_by(|a, b| {
            let turn = |i: usize| self.middle(i).to_angle();
            turn(*a).total_cmp(&turn(*b))
        });
        doors.dedup();
        doors
    }

    fn ways(&self, world: &WorldPack) -> Vec<RoadSpline> {
        let doors = self.doors(world);
        let n = doors.len();
        let markets = (self.plan.civics.iter()).filter(|c| c.kind == CivicKind::Market);
        let squares: Vec<usize> = (markets.map(|c| c.pos))
            .chain([Vec2::ZERO])
            .filter_map(|p| self.open_near(p, 90.0, TURN_M))
            .collect();
        let mut pairs: Vec<(usize, usize)> =
            (0..n / 2).map(|i| (doors[i], doors[i + n / 2])).collect();
        // One without a partner goes to the market; the rest go to their neighbours.
        if n % 2 == 1 {
            pairs.extend(squares.first().map(|s| (doors[n - 1], *s)));
        }
        if n > 3 {
            pairs.extend((0..n).step_by(2).map(|i| (doors[i], doors[(i + 1) % n])));
        }
        // How often a cell has been used.
        let mut used = vec![0u8; self.room.len()];
        let mut ways = Vec::new();
        for (a, b) in pairs {
            let through = self.search(a, Some(b), &used);
            // As far as one comes from each end, if there is no way between them.
            let found = match through {
                Some(way) => vec![way],
                None => [a, b]
                    .iter()
                    .filter_map(|a| self.search(*a, None, &used))
                    .collect(),
            };
            for cells in found.into_iter().filter(|c| c.len() > 110) {
                let (points, room) = self.straightened(&cells);
                for i in cells {
                    let around = (-4..=4).flat_map(|k: i32| (-4..=4).map(move |l: i32| (k, l)));
                    for (k, l) in around {
                        let j = i as i32 + k + l * self.cols as i32;
                        if let Some(u) = used.get_mut(j as usize) {
                            *u = 1;
                        }
                    }
                }
                let world_of = |p: &Vec2| self.plan.center + p.as_dvec2();
                ways.push(RoadSpline {
                    name: self.plan.settlement.clone(),
                    width_m: 2.0 * room,
                    paved: true,
                    points: points.iter().map(world_of).collect(),
                });
            }
        }
        ways
    }

    /// The way from `a` to `b` that is short and wide, and rather new. Without `b` to a far place in the town where a
    /// cart can turn.
    fn search(&self, a: usize, b: Option<usize>, used: &[u8]) -> Option<Vec<usize>> {
        let back = |end: usize, from: &[usize]| {
            let mut way = vec![end];
            while let Some(&i) = way.last().filter(|i| **i != a) {
                way.push(from[i]);
            }
            way.reverse();
            way
        };
        let mut best = vec![f32::MAX; self.room.len()];
        let mut from = vec![usize::MAX; self.room.len()];
        let mut open = BinaryHeap::from([(Reverse(0u32), a)]);
        best[a] = 0.0;
        while let Some((Reverse(cost), i)) = open.pop() {
            if Some(i) == b {
                return Some(back(i, &from));
            }
            if cost as f32 > best[i] * 16.0 + 1.0 {
                continue;
            }
            let (x, y) = ((i % self.cols) as i32, (i / self.cols) as i32);
            for (dx, dy) in (-1..=1).flat_map(|k| (-1..=1).map(move |l| (k, l))) {
                let (k, l) = (x + dx, y + dy);
                if (dx, dy) == (0, 0)
                    || k < 0
                    || l < 0
                    || k as usize >= self.cols
                    || l as usize >= self.rows
                {
                    continue;
                }
                let j = k as usize + self.cols * l as usize;
                let room = self.room[j];
                if room < ROOM_M {
                    continue;
                }
                let narrow = (WIDE_M - room).max(0.0) / (WIDE_M - ROOM_M);
                let step = CELL_M * Vec2::new(dx as f32, dy as f32).length();
                let cost = best[i] + step * (1.0 + 2.0 * narrow + 0.8 * used[j] as f32);
                if cost < best[j] {
                    (best[j], from[j]) = (cost, i);
                    open.push((Reverse((cost * 16.0) as u32), j));
                }
            }
        }
        if b.is_some() {
            return None;
        }
        let turn = |i: &usize| {
            let far = (150.0..LONGEST_M).contains(&best[*i]);
            far && self.room[*i] > TURN_M
                && polygon_distance(&self.plan.wall, self.middle(*i)) < -20.0
        };
        let end = (0..best.len())
            .filter(turn)
            .max_by(|a, b| best[*a].total_cmp(&best[*b]));
        end.map(|i| back(i, &from))
    }

    /// Straight stretches in place of the steps from cell to cell, and the room beside all of them.
    fn straightened(&self, cells: &[usize]) -> (Vec<Vec2>, f32) {
        let least = |a: Vec2, b: Vec2| {
            let steps = a.distance(b).ceil().max(1.0) as i32;
            (0..=steps)
                .map(|k| {
                    self.cell(a.lerp(b, k as f32 / steps as f32))
                        .map_or(0.0, |i| self.room[i])
                })
                .fold(f32::MAX, f32::min)
        };
        let mut points = vec![self.middle(cells[0])];
        let mut i = 0;
        while i + 1 < cells.len() {
            let mut best = i + 1;
            // As wide as the way itself, as far as that goes.
            let mut wide = WIDE_M;
            for j in i + 1..cells.len().min(i + 240) {
                wide = wide.min(self.room[cells[j]]);
                if least(self.middle(cells[i]), self.middle(cells[j])) >= (0.85 * wide).max(ROOM_M)
                {
                    best = j;
                }
            }
            points.push(self.middle(cells[best]));
            i = best;
        }
        // Cut the corners a little, where there is room.
        let mut round = vec![points[0]];
        for w in points.windows(3) {
            let to =
                |p: Vec2| w[1] + (p - w[1]).normalize_or_zero() * (w[1].distance(p) * 0.5).min(4.0);
            let (a, c) = (to(w[0]), to(w[2]));
            if least(a, c) >= ROOM_M.max(0.7 * least(w[0], w[1])) {
                round.extend([a, c]);
            } else {
                round.push(w[1]);
            }
        }
        round.extend(points[1..].last());
        round.dedup();
        let room = (round.windows(2))
            .map(|w| least(w[0], w[1]))
            .fold(WIDE_M, f32::min);
        (round, room)
    }
}

/// Close the cells where `s` stands in the way.
fn block(room: &mut [f32], level: &[f32], cols: usize, s: &Solid) {
    // Walls are thinner than a cell.
    let half = s.half + Vec3::new(0.5, 0.5, 0.0) * CELL_M;
    let x = (s.rot * Vec3::X).truncate().abs() * half.x;
    let y = (s.rot * Vec3::Y).truncate().abs() * half.y;
    let z = (s.rot * Vec3::Z).truncate().abs() * half.z;
    let (at, reach) = (s.pos.truncate(), x + y + z);
    let most = Vec2::new(cols as f32, (room.len() / cols) as f32);
    let from = ((at - reach) / CELL_M)
        .floor()
        .clamp(Vec2::ZERO, most)
        .as_uvec2();
    let to = ((at + reach) / CELL_M)
        .ceil()
        .clamp(Vec2::ZERO, most)
        .as_uvec2();
    let back = s.rot.inverse();
    for y in from.y..to.y {
        for x in from.x..to.x {
            let i = x as usize + cols * y as usize;
            if room[i] == 0.0 {
                continue;
            }
            let p = (Vec2::new(x as f32, y as f32) + 0.5) * CELL_M - at;
            let inside = |up: f32| {
                let q = back * p.extend(level[i] + up - s.pos.z);
                let r = q.abs() / half;
                r.max_element() < 1.0
                    && match s.shape {
                        Shape::Cylinder => r.truncate().length() < 1.0,
                        // The opening below it.
                        Shape::Arch => {
                            let clear = (1.0 - (q.x / s.half.x).powi(2)).max(0.0).sqrt();
                            q.z / s.half.z > 2.0 * clear - 1.0
                        }
                        _ => true,
                    }
            };
            if [0.35, 1.0, 1.8, TALL_M].into_iter().any(inside) {
                room[i] = 0.0;
            }
        }
    }
}

/// Fill in the metres to the nearest closed cell, up to `WIDE_M`.
fn spread(room: &mut [f32], cols: usize) {
    let rows = room.len() / cols;
    room.iter_mut().for_each(|r| *r = r.min(WIDE_M));
    let (straight, across) = (CELL_M, CELL_M * std::f32::consts::SQRT_2);
    let ways = [
        (-1, -1, across),
        (0, -1, straight),
        (1, -1, across),
        (-1, 0, straight),
    ];
    for back in [false, true] {
        for k in 0..room.len() {
            let (i, sign) = if back {
                (room.len() - 1 - k, -1)
            } else {
                (k, 1)
            };
            let (x, y) = ((i % cols) as i32, (i / cols) as i32);
            for (dx, dy, far) in ways {
                let (a, b) = (x + dx * sign, y + dy * sign);
                let inside = a >= 0 && b >= 0 && (a as usize) < cols && (b as usize) < rows;
                let other = if inside {
                    room[a as usize + cols * b as usize]
                } else {
                    0.0
                };
                room[i] = room[i].min(other + far);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carts_can_go_through_the_towns() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        let count = |c: &&CityPlan| (world.streets.iter()).any(|s| s.name == c.settlement);
        let walled: Vec<&CityPlan> = world.cities.iter().filter(|c| c.wall.len() > 2).collect();
        let without: Vec<&str> = (walled.iter().filter(|c| !count(c)))
            .map(|c| c.settlement.as_str())
            .collect();
        println!(
            "{} ways in {} towns, none in {without:?}",
            world.streets.len(),
            walled.len()
        );
        assert!(without.len() * 3 < walled.len());
        // Nothing stands within a cart's reach of the ways of the greatest of them.
        for name in ["Kholinar", "Azimir", "Vedenar"] {
            let plan = walled.iter().find(|c| c.settlement == name).unwrap();
            let town = Town::new(world, plan).unwrap();
            let ways: Vec<_> = world.streets.iter().filter(|s| s.name == name).collect();
            assert!(ways.len() > 1, "{name} has {} ways", ways.len());
            for way in ways {
                for w in way.points.windows(2) {
                    let p = (w[0].midpoint(w[1]) - plan.center).as_vec2();
                    let room = town.cell(p).map_or(0.0, |i| town.room[i]);
                    assert!(room > 1.9, "{room} m beside {p} in {name}");
                }
            }
        }
    }
}
