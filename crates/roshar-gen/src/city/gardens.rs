//! Public gardens in place of some blocks of a town. What grows there by itself stays; people have put a low wall
//! around it, coloured shalebark along that, and a basin or an old shalebark in the middle. That there are gardens of
//! shalebark is from the books, how these look is ours.

use roshar_pack::Ground;

use super::parts::Tint;
use super::*;
use crate::noise::grad_noise2;

/// Of the blocks of a town.
const SHARE: f32 = 0.075;
const STONE: Material = Material::FieldStone;
const PALE_STONE: Tint = [0.92, 0.88, 0.80];
const LEAF: Material = Material::Canvas;
const COLOURS: [Tint; 7] = [
    [0.86, 0.34, 0.40],
    [0.92, 0.56, 0.26],
    [0.58, 0.38, 0.72],
    [0.30, 0.58, 0.66],
    [0.88, 0.74, 0.32],
    [0.40, 0.66, 0.34],
    [0.34, 0.56, 0.30],
];
const GREENS: [Tint; 3] = [[0.38, 0.62, 0.28], [0.52, 0.66, 0.30], [0.28, 0.52, 0.34]];

/// Whether a block of the plan is a garden.
pub(super) fn is_garden(plan: &CityPlan, block: &[Vec2], middle: Vec2) -> bool {
    let roll = hash2(0x6A2D, middle.x.to_bits() as i64, middle.y.to_bits() as i64);
    let free = |c: &Civic| polygon_distance(block, c.pos) > c.kind.half_m().length() * c.size + 4.0;
    // Nobody tends one in a town that was given up.
    plan.style.burnt == 0.0
        && u64_to_f32(splitmix64(roll)) < SHARE
        && area(block) > 420.0
        // The middle of a bent one can be outside.
        && polygon_distance(block, middle) < -6.0
        && plan.civics.iter().all(free)
}

fn area(block: &[Vec2]) -> f32 {
    let next = |i: usize| block[(i + 1) % block.len()];
    let twice = (0..block.len()).map(|i| block[i].perp_dot(next(i)));
    twice.sum::<f32>() * 0.5
}

/// How far from the middle its benches stand.
fn ring_m(block: &[Vec2], c: Vec2) -> f32 {
    (-polygon_distance(block, c) * 0.55).clamp(2.6, 5.0)
}

impl City {
    /// Beds along the wall, a paved middle, paths to the gates, and moss between them, or a lawn in Shinovar. `p` is
    /// relative to the centre.
    pub fn garden_ground(&self, p: Vec2, shin: bool) -> Ground {
        let inside = |b: &&Vec<Vec2>| polygon_distance(b, p) < 0.6;
        let Some(block) = self.gardens.iter().find(inside) else {
            return Ground::Cobble;
        };
        let c = block.iter().sum::<Vec2>() / block.len() as f32;
        let edge = polygon_distance(block, p);
        if edge > -1.2 || p.distance(c) < ring_m(block, c) + 1.3 {
            Ground::Cobble
        } else if gates(block).any(|g| segment_distance(p, g, c) < 1.2) {
            Ground::Road
        } else if edge > -3.4 {
            Ground::Farmland
        } else if shin || moss(p) {
            // Moss in patches: soft lawns are only in Shinovar.
            Ground::ShinGrass
        } else {
            Ground::HighlandRock
        }
    }
}

fn moss(p: Vec2) -> bool {
    let p = p.as_dvec2();
    grad_noise2(0x6A05, p / 2.3) + grad_noise2(0x6A06, p / 7.0) > 0.12
}

/// The two longest sides are open in their middle.
fn gates(block: &[Vec2]) -> impl Iterator<Item = Vec2> {
    let next = |i: usize| block[(i + 1) % block.len()];
    let mut sides: Vec<_> = (0..block.len()).map(|i| (block[i], next(i))).collect();
    sides.sort_by(|a, b| b.0.distance(b.1).total_cmp(&a.0.distance(a.1)));
    let long = |s: &(Vec2, Vec2)| s.0.distance(s.1) > 13.0;
    (sides.into_iter().take(2).filter(long)).map(|(a, b)| (a + b) * 0.5)
}

impl Builder<'_> {
    pub(super) fn town_gardens(&mut self) {
        let city = self.city;
        let biome = geo_sample(self.world, city.plan.center).biome;
        let shin = biome == roshar_pack::Biome::Shinovar;
        for block in &city.gardens {
            self.town_garden(block, shin);
        }
    }

    fn town_garden(&mut self, block: &[Vec2], shin: bool) {
        let c = block.iter().sum::<Vec2>() / block.len() as f32;
        let mut dice = Dice::at(self.world, c, 0x6A01);
        let edge = grown(block, -0.9);
        let sides: Vec<(Vec2, Vec2)> = (0..edge.len())
            .map(|i| (edge[i], edge[(i + 1) % edge.len()]))
            .filter(|(a, b)| a.distance(*b) > 1.0)
            .collect();
        let gates: Vec<Vec2> = gates(block).collect();
        // One kind along the whole wall, with others between.
        let (kind, second) = (dice.pick(&COLOURS), dice.pick(&COLOURS));
        for &(a, b) in &sides {
            let (long, x) = (a.distance(b), (b - a).normalize());
            let gate = (gates.iter()).find(|g| segment_distance(**g, a, b) < 1.2);
            let half = gate.map_or(long * 0.5, |g| (*g - a).dot(x));
            let gate = if gate.is_some() { 1.5 } else { 0.0 };
            for (from, to) in [(0.0, half - gate), (half + gate, long)] {
                let n = ((to - from) / 6.0f32).ceil().max(1.0);
                for k in 0..n as usize {
                    let at = |k: usize| {
                        let p = a + x * (from + (to - from) * k as f32 / n);
                        p.extend(self.z(p) + 0.62)
                    };
                    let (p, q) = (at(k), at(k + 1));
                    self.sloped(p, q, 0.24, 1.3, Shape::Box, STONE, PALE_STONE, 11);
                }
            }
            if gate > 0.0 {
                for s in [half - gate, half + gate] {
                    let p = a + x * s;
                    let z = self.z(p);
                    let post = Lot {
                        c: p,
                        half: Vec2::splat(0.32),
                        yaw: x.to_angle(),
                    };
                    self.block(post, z - 0.6, z + 1.25, Shape::Box, STONE, PALE_STONE, 11);
                }
            }
            // The inside is at the left.
            let mut s = 2.0;
            while s < long - 1.5 {
                let p = a + x * s + x.perp() * dice.range(1.0, 1.7);
                s += dice.range(0.9, 1.9);
                if (s - half).abs() < gate + 2.0 || polygon_distance(block, p) > -1.6 {
                    continue;
                }
                let roll = dice.unit();
                let tint = if roll < 0.55 { kind } else { second };
                if shin {
                    let wide = dice.range(0.7, 1.0);
                    let green = dice.pick(&GREENS);
                    self.grows(p, Shape::Fronds, wide, wide * 1.5, green, &mut dice);
                } else if roll < 0.62 {
                    let high = dice.range(0.8, 1.6);
                    self.grows(p, Shape::Coral, high * 0.62, high, tint, &mut dice);
                } else {
                    let green = dice.pick(&GREENS);
                    let wide = dice.range(0.6, 1.1);
                    self.grows(p, Shape::Fronds, wide, wide * 1.3, green, &mut dice);
                }
            }
        }

        // Benches around the middle.
        let room = -polygon_distance(&edge, c);
        let ring = ring_m(block, c);
        if shin || area(block) > 700.0 && room > 6.0 {
            let z = self.z(c);
            let water = [0.10, 0.52, 1.9];
            self.column(c, z - 0.8, z + 0.55, (2.3, 2.2), STONE, PALE_STONE, 10);
            self.column(c, z, z + 0.6, (1.9, 1.9), Material::Bronze, water, 11);
            self.column(c, z, z + 1.5, (0.34, 0.24), STONE, PALE_STONE, 12);
        } else {
            let high = dice.range(3.0, 4.6);
            self.grows(c, Shape::Coral, high * 0.48, high, kind, &mut dice);
        }
        let turn = dice.range(0.0, TAU);
        for k in 0..4 {
            let a = turn + k as f32 / 4.0 * TAU;
            let bench = Lot {
                c: c + Vec2::from_angle(a) * ring,
                half: Vec2::new(0.9, 0.2),
                yaw: a + FRAC_PI_2,
            };
            let z = self.z(bench.c);
            let wood = Material::Timber;
            self.block(bench, z + 0.40, z + 0.47, Shape::Box, wood, [0.8; 3], 12);
            for side in [-0.68f32, 0.68] {
                let leg = Lot {
                    c: bench.c + Vec2::from_angle(bench.yaw) * side,
                    half: Vec2::new(0.07, 0.17),
                    ..bench
                };
                self.block(leg, z - 0.3, z + 0.40, Shape::Box, STONE, PALE_STONE, NEAR);
            }
        }
        self.lamp(c + Vec2::from_angle(turn + 0.8) * (ring + 0.8), 3.2);

        if shin {
            return;
        }
        // Grass in tufts, which here draws back into the rock before a storm.
        for _ in 0..(area(block) / 14.0).min(140.0) as usize {
            let a = dice.range(0.0, TAU);
            let far = (area(block) * 0.45).sqrt();
            let p = c + Vec2::from_angle(a) * far * dice.unit().sqrt();
            let path = gates.iter().any(|g| segment_distance(p, *g, c) < 1.8);
            if path || p.distance(c) < ring + 1.8 || polygon_distance(&edge, p) > -2.4 {
                continue;
            }
            let (wide, green) = (dice.range(0.35, 0.8), dice.pick(&GREENS));
            self.grows(p, Shape::Fronds, wide, wide * 0.8, green, &mut dice);
        }

        // Some large ones, as they grow in a hundred years without a storm.
        for _ in 0..(area(block) / 110.0).min(12.0) as usize {
            let a = dice.range(0.0, TAU);
            let p = c + Vec2::from_angle(a) * dice.range(ring + 2.0, ring + 22.0);
            if polygon_distance(&edge, p) > -2.6 {
                continue;
            }
            let high = dice.range(2.6, 4.8);
            let (green, wide) = (dice.pick(&GREENS), high * 0.46);
            self.grows(
                p,
                Shape::Coral,
                wide,
                high,
                green.map(|c| c * 0.7),
                &mut dice,
            );
            // Leaves in its forks.
            for k in 0..4 {
                let a = turn + k as f32 * 2.1;
                let at = p + Vec2::from_angle(a) * wide * if k == 0 { 0.0 } else { 0.55 };
                let up = high * if k == 0 { 0.74 } else { 0.56 };
                let half = Vec3::new(wide * 0.62, wide * 0.62, high * 0.17);
                let at = at.extend(self.z(p) + up + half.z * 0.5);
                let rot = Quat::from_rotation_z(a);
                self.put(at, rot, half, Shape::Fronds, LEAF, green, 11);
            }
        }
    }

    fn grows(&mut self, p: Vec2, shape: Shape, wide: f32, high: f32, tint: Tint, dice: &mut Dice) {
        let tone = dice.range(0.85, 1.12);
        let half = Vec3::new(wide, wide, high * 0.5);
        let at = p.extend(self.z(p) + half.z - 0.05);
        let rot = Quat::from_rotation_z(dice.range(0.0, TAU));
        let lod = if high > 1.8 { 11 } else { NEAR };
        self.put(at, rot, half, shape, LEAF, tint.map(|c| c * tone), lod);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn towns_have_gardens_without_houses_in_them() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        let (mut blocks, mut gardens) = (0, 0);
        for city in &crate::land::land(world).cities {
            blocks += city.blocks.len();
            gardens += city.gardens.len();
            for g in &city.gardens {
                let c = g.iter().sum::<Vec2>() / g.len() as f32;
                let at = city.plan.center + c.as_dvec2();
                println!(
                    "{} {:.0},{:.0} {:.0} m2",
                    city.plan.settlement,
                    at.x,
                    at.y,
                    area(g)
                );
                assert_eq!(city.within(at), CityGround::Garden);
                for gate in gates(g) {
                    let way = |k: u8| gate.lerp(c, k as f32 / 10.0);
                    assert!((1..10).all(|k| polygon_distance(g, way(k)) < 0.0));
                }
            }
        }
        let share = gardens as f32 / (gardens + blocks) as f32;
        assert!((0.03..0.10).contains(&share), "{share}");
    }
}
