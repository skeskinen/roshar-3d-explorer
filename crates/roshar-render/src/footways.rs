//! What people can walk on above the ground: stairs, terraces, quays and bridges, found by walking there from the
//! ground step by step over the solids of a chunk.

use crate::crowd::Block;
use glam::{Vec2, Vec3};
use roshar_pack::{Material, Shape};

/// The highest step someone takes.
const STEP_M: f32 = 0.3;
/// Looks at the way from one cell to the next, a metre apart.
const LOOKS: i32 = 8;
/// Levels over each other at one place that are looked at.
const LEVELS: usize = 3;

/// A solid with a top to walk on.
#[derive(Clone, Copy)]
struct Slab {
    pos: Vec3,
    back: glam::Quat,
    half: Vec3,
    round: bool,
}

impl Slab {
    fn of(b: &Block) -> Option<Self> {
        let flat = b.half.truncate();
        let shape = matches!(b.shape, Shape::Box | Shape::Cylinder | Shape::Arch);
        let wide = flat.max_element() > 0.45 && flat.min_element() > 0.1;
        let up = (b.rot * Vec3::Z).z;
        (shape
            && wide
            && up > 0.85
            && b.material != Material::Canvas
            && !b.is_house()
            && !b.is_stall())
        .then(|| Self {
            pos: b.pos,
            back: b.rot.inverse(),
            half: b.half,
            round: b.shape == Shape::Cylinder,
        })
    }

    /// Height of its top over a point.
    fn top(&self, p: Vec2) -> Option<f32> {
        // Straight up from there, in its own frame, until the plane of the top.
        let from = self.back * (p.extend(self.pos.z) - self.pos);
        let up = self.back * Vec3::Z;
        let t = (self.half.z - from.z) / up.z;
        let at = (from + up * t).truncate();
        let inside = if self.round {
            at.length() <= self.half.y
        } else {
            at.x.abs() <= self.half.x && at.y.abs() <= self.half.y
        };
        inside.then_some(self.pos.z + t)
    }
}

/// The slabs near a square of `side` cells of a metre.
pub(crate) struct Footways {
    side: i32,
    slabs: Vec<Slab>,
    /// For each cell the first of its entries in `list`, and the end after the last.
    first: Vec<u32>,
    list: Vec<u16>,
}

impl Footways {
    /// `None` where there is nothing of the kind.
    pub fn new(blocks: &[Block], side: i32) -> Option<Self> {
        let mut slabs = Vec::new();
        let mut held: Vec<Vec<u16>> = vec![Vec::new(); (side * side) as usize];
        for slab in blocks.iter().filter_map(Slab::of).take(u16::MAX as usize) {
            let rot = slab.back.inverse();
            let reach = [
                rot * Vec3::X * slab.half.x,
                rot * Vec3::Y * slab.half.y,
                rot * Vec3::Z * slab.half.z,
            ];
            let reach: Vec2 = reach.iter().map(|v| v.truncate().abs()).sum();
            let lo = (slab.pos.truncate() - reach).floor().as_ivec2();
            let hi = (slab.pos.truncate() + reach).floor().as_ivec2();
            for y in lo.y.max(0)..=hi.y.min(side - 1) {
                for x in lo.x.max(0)..=hi.x.min(side - 1) {
                    held[(x + side * y) as usize].push(slabs.len() as u16);
                }
            }
            slabs.push(slab);
        }
        let mut first = vec![0];
        let mut list = Vec::new();
        for h in held {
            list.extend(h);
            first.push(list.len() as u32);
        }
        (!list.is_empty()).then_some(Self {
            side,
            slabs,
            first,
            list,
        })
    }

    fn slabs_at(&self, p: Vec2) -> impl Iterator<Item = &Slab> {
        let q = p.floor().as_ivec2();
        let i = q.min_element() >= 0 && q.max_element() < self.side;
        let i = i.then_some((q.x + self.side * q.y) as usize);
        let held = i.map_or(0..0, |i| self.first[i] as usize..self.first[i + 1] as usize);
        self.list[held].iter().map(|k| &self.slabs[*k as usize])
    }

    /// The highest top over a point that is no further from the height `z` than `reach`.
    pub fn top_near(&self, p: Vec2, z: f32, reach: f32) -> Option<f32> {
        (self.slabs_at(p))
            .filter_map(|s| s.top(p))
            .filter(|t| (t - z).abs() <= reach)
            .reduce(f32::max)
    }

    /// The height someone comes to who walks straight from `a` at the height `z` to `b`, and whether that is a
    /// slab. `ground` is not a number where nobody walks.
    fn walk(&self, a: Vec2, z: f32, b: Vec2, ground: impl Fn(Vec2) -> f32) -> Option<(f32, bool)> {
        let mut now = (z, false);
        for k in 1..=LOOKS {
            let p = a.lerp(b, k as f32 / LOOKS as f32);
            let earth = Some(ground(p)).filter(|g| (g - now.0).abs() <= STEP_M);
            now = match (self.top_near(p, now.0, STEP_M), earth) {
                (Some(t), Some(g)) if g > t => (g, false),
                (Some(t), _) => (t, true),
                (None, Some(g)) => (g, false),
                _ => return None,
            };
        }
        Some(now)
    }

    /// Open the cells that can be reached on slabs from those that are `open`, whose heights are in `z`, and put the
    /// height of the way there. Of ways over each other the highest counts; where a way cannot go on
    /// to the next cell, the lower of the two is closed. Gives which cells are on slabs.
    pub fn open(
        &self,
        blocks: &[Block],
        open: &mut [bool],
        z: &mut [f32],
        ground: impl Fn(Vec2) -> f32,
    ) -> Vec<bool> {
        let n = self.side;
        let middle = |i: usize| Vec2::new((i as i32 % n) as f32, (i as i32 / n) as f32) + 0.5;
        let held = |i: usize| self.first[i] < self.first[i + 1];
        let around = |i: usize| {
            let (x, y) = (i as i32 % n, i as i32 / n);
            [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .into_iter()
                .map(move |(k, l)| (x + k, y + l))
                .filter(move |(x, y)| (0..n).contains(x) && (0..n).contains(y))
                .map(move |(x, y)| (x + n * y) as usize)
        };
        let mut levels: Vec<Vec<f32>> = vec![Vec::new(); open.len()];
        let mut next: Vec<(usize, f32)> = (0..open.len())
            .filter(|i| open[*i] && around(*i).any(held))
            .map(|i| (i, z[i]))
            .collect();
        while let Some((i, from)) = next.pop() {
            for j in around(i) {
                if !held(j) || levels[j].len() >= LEVELS {
                    continue;
                }
                let Some((up, true)) = self.walk(middle(i), from, middle(j), &ground) else {
                    continue;
                };
                if levels[j].iter().any(|l| (l - up).abs() < STEP_M)
                    || !clear(blocks, middle(j), up)
                {
                    continue;
                }
                levels[j].push(up);
                next.push((j, up));
            }
        }
        let mut raised = vec![false; open.len()];
        for (i, l) in levels.iter().enumerate() {
            if let Some(top) = l.iter().copied().reduce(f32::max) {
                (open[i], z[i], raised[i]) = (true, top, true);
            }
        }
        for i in (0..open.len()).filter(|i| raised[*i]) {
            for j in around(i) {
                if !open[j] {
                    continue;
                }
                let goes = |a: usize, b: usize| {
                    (self.walk(middle(a), z[a], middle(b), &ground))
                        .is_some_and(|w| (w.0 - z[b]).abs() < STEP_M)
                };
                if !goes(i, j) && !goes(j, i) {
                    let low = if z[i] < z[j] { i } else { j };
                    open[low] = false;
                }
            }
        }
        raised
    }
}

/// Whether someone has room on a floor of this height.
fn clear(blocks: &[Block], p: Vec2, z: f32) -> bool {
    blocks.iter().all(|b| {
        if (b.pos.truncate() - p).length() > b.half.length() + 0.5 || b.shape == Shape::Overhang {
            return true;
        }
        let back = b.rot.inverse();
        [0.75, 1.25, 1.75].iter().all(|up| {
            let out = (back * (p.extend(z + up) - b.pos)).abs() - b.half;
            out.max_element() > 0.35
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    fn block(pos: Vec3, half: Vec3) -> Block {
        Block {
            pos,
            rot: Quat::IDENTITY,
            half,
            shape: Shape::Box,
            material: Material::CremStone,
        }
    }

    /// Stairs in the west lead up to a bridge over a ditch of 3 m, and stairs in the east down again.
    #[test]
    fn a_bridge_is_reached_by_its_stairs_only() {
        let mut blocks = vec![block(Vec3::new(20.0, 10.0, 1.8), Vec3::new(8.0, 1.5, 0.2))];
        for k in 0..10 {
            let high = 0.1 * (k + 1) as f32;
            for x in [9.0 + 0.3 * k as f32 + 0.15, 31.0 - 0.3 * k as f32 - 0.15] {
                blocks.push(block(Vec3::new(x, 10.0, high), Vec3::new(0.15, 1.5, high)));
            }
        }
        let ditch = |x: f32| (15.0..25.0).contains(&x);
        let ground = |p: Vec2| if ditch(p.x) { -3.0 } else { 0.0 };
        const N: i32 = 40;
        let run = |blocks: &[Block]| {
            let ways = Footways::new(blocks, N).unwrap();
            let cells = (N * N) as usize;
            let (mut open, mut z) = (vec![false; cells], vec![0.0; cells]);
            for i in 0..cells {
                let p = Vec2::new((i as i32 % N) as f32, (i as i32 / N) as f32) + 0.5;
                z[i] = ground(p);
                // As the crowd sees it: not under or beside solids.
                open[i] = !((8.5..31.5).contains(&p.x) && (8.2..11.8).contains(&p.y)) || ditch(p.x);
            }
            let raised = ways.open(blocks, &mut open, &mut z, ground);
            (ways, open, z, raised)
        };
        let at = |x: i32, y: i32| (x + N * y) as usize;
        let (ways, open, z, raised) = run(&blocks);
        for x in 10..30 {
            assert!(open[at(x, 10)] && raised[at(x, 10)], "closed at {x}");
        }
        assert_eq!(z[at(20, 10)], 2.0);
        assert!((0.2..1.8).contains(&z[at(10, 10)]), "{}", z[at(10, 10)]);
        // Beside the bridge nobody walks through its side, further away they do.
        assert!(!open[at(20, 7)] && open[at(20, 5)]);
        assert_eq!(ways.top_near(Vec2::new(20.0, 10.0), 2.1, STEP_M), Some(2.0));
        assert_eq!(ways.top_near(Vec2::new(20.0, 10.0), -3.0, STEP_M), None);
        // Without its stairs nobody comes up.
        let (_, open, z, raised) = run(&blocks[..1]);
        assert!(!raised.contains(&true));
        assert!(open[at(20, 10)] && z[at(20, 10)] == -3.0);
    }
}
