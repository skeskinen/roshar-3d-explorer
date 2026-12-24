//! Yeddaw: house fronts all along the walls of its slots, up to the fields; galleries, awnings and
//! lamps in the streets, bridges over them, and the Grand Indicium in the pit in the middle.

use super::parts::{BRONZE, Tint};
use super::*;
use crate::yeddaw_ground::*;

const IVORY: Tint = [0.96, 0.89, 0.76];
const CLAY: Tint = [0.90, 0.72, 0.52];
const TEAL: Tint = [0.36, 0.92, 0.96];
const STONE: Material = Material::PaleLimestone;

/// A line with places on it by their distance from its start.
pub(super) struct Course<'a> {
    pts: &'a [Vec2],
    at: Vec<f32>,
}

impl<'a> Course<'a> {
    pub(super) fn new(pts: &'a [Vec2]) -> Self {
        let mut at = vec![0.0];
        for w in pts.windows(2) {
            at.push(at.last().unwrap() + w[0].distance(w[1]));
        }
        Self { pts, at }
    }
    pub(super) fn length(&self) -> f32 {
        *self.at.last().unwrap()
    }
    pub(super) fn point(&self, s: f32) -> Vec2 {
        let i = (self.at.partition_point(|&a| a <= s)).clamp(1, self.pts.len() - 1);
        let t = (s - self.at[i - 1]) / (self.at[i] - self.at[i - 1]).max(1e-3);
        self.pts[i - 1].lerp(self.pts[i], t)
    }
    /// Direction, averaged over a few metres.
    pub(super) fn along(&self, s: f32) -> Vec2 {
        let (a, b) = ((s - 3.0).max(0.0), (s + 3.0).min(self.length()));
        (self.point(b) - self.point(a)).normalize_or(Vec2::X)
    }
}

/// Lots by the cell they lie in.
#[derive(Default)]
pub(super) struct Taken(std::collections::HashMap<(i32, i32), Vec<Lot>>);

impl Taken {
    fn key(p: Vec2) -> (i32, i32) {
        let c = (p / 24.0).floor();
        (c.x as i32, c.y as i32)
    }
    pub(super) fn hits(&self, lot: &Lot) -> bool {
        let (x, y) = Self::key(lot.c);
        (x - 1..=x + 1)
            .flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y)))
            .filter_map(|k| self.0.get(&k))
            .flatten()
            .any(|l| l.overlaps(lot))
    }
    pub(super) fn add(&mut self, lot: Lot) {
        self.0.entry(Self::key(lot.c)).or_default().push(lot);
    }
}

fn circle(c: Vec2, r: f32) -> Vec<Vec2> {
    let n = (r * 0.9) as usize;
    (0..=n)
        .map(|i| c + Vec2::from_angle(i as f32 / n as f32 * TAU) * r)
        .collect()
}

impl Builder<'_> {
    pub(super) fn yeddaw(&mut self) {
        let town = slots();
        let mut taken = Taken::default();
        // Squares first, so that their rounds are closed.
        for &(c, r) in &town.squares {
            let ring = circle(c, r);
            self.fronts(&Course::new(&ring), 0.0, &[-1.0], &mut taken);
        }
        for (line, half) in &town.streets {
            self.fronts(&Course::new(line), *half, &[-1.0, 1.0], &mut taken);
        }
        for ramp in &town.ramps {
            self.fronts(&Course::new(ramp), 6.0, &[-1.0, 1.0], &mut taken);
        }
        self.streets_of_yeddaw(town);
        self.squares_of_yeddaw(town);
        self.ways_in(town);
        self.grand_indicium();
    }

    /// Height of the fields over a slot at `p`.
    fn fields(&self, p: Vec2) -> f32 {
        self.z(p) + cut(p, crate::geology::GROUND_TRUTH_CELL_M).depth
    }

    /// Houses in the walls along a line, `half` away from it.
    fn fronts(&mut self, line: &Course, half: f32, sides: &[f32], taken: &mut Taken) {
        let town = slots();
        for &side in sides {
            let mut s = 0.0;
            while s < line.length() {
                let mut dice = Dice::at(self.world, line.point(s) * side, 0x4BA1);
                let wide = dice.range(6.0, 11.0);
                let mid = s + wide * 0.5;
                if mid > line.length() {
                    break;
                }
                let n = line.along(mid).perp() * side;
                let lot = Lot {
                    c: line.point(mid) + n * (half + HOUSE_M * 0.5),
                    half: Vec2::new(wide * 0.5, HOUSE_M * 0.5),
                    yaw: n.y.atan2(n.x) - FRAC_PI_2,
                };
                // The streets that open here stay clear.
                let [a, b, c, d] = lot.corners();
                let clear = [a, b, (a + b) * 0.5, lot.c, c, d]
                    .iter()
                    .all(|&p| town.street(p) > -0.35);
                if !clear || taken.hits(&lot) {
                    s += 0.8;
                    continue;
                }
                s += wide;
                let floor = self.z((a + b) * 0.5);
                let rim = self.fields(lot.c);
                if rim - floor < 4.6 {
                    continue;
                }
                taken.add(lot);
                self.front(lot, floor, rim, &mut dice);
            }
        }
    }

    fn front(&mut self, lot: Lot, floor: f32, rim: f32, dice: &mut Dice) {
        let style = &self.city.plan.style;
        let tone = dice.range(0.90, 1.08);
        let paint = dice.pick(&style.houses).map(|c| c * tone);
        let wall = style.front;
        let earth = [0.74, 0.64, 0.50];
        self.block(lot, floor - 0.8, rim - 0.1, Shape::Box, wall, paint, 8);
        // Its flat roof is a low wall along the edge of the fields.
        let roof = Lot {
            half: lot.half + Vec2::new(0.02, 0.35),
            ..lot
        };
        let kerb = rim + dice.range(0.35, 0.75);
        self.block(
            roof,
            rim - 0.5,
            kerb,
            Shape::Box,
            Material::CremStone,
            earth,
            8,
        );
        self.awnings(&lot, floor, floor + STOREY_M, dice);
        let x = Vec2::from_angle(lot.yaw);
        let out = -x.perp();
        let ledge = |along: f32, off: f32, hx: f32, hy: f32| Lot {
            c: lot.c + x * along + out * (lot.half.y + off),
            half: Vec2::new(hx, hy),
            yaw: lot.yaw,
        };
        let wood = Material::Timber;
        if rim - floor > 9.0 && dice.unit() < 0.42 {
            // A gallery along an upper floor.
            let storeys = ((rim - floor) / STOREY_M).round().max(2.0);
            let up = (1.0 + (dice.unit() * (storeys - 1.0)).floor()) * (rim - floor) / storeys;
            let z = floor + up;
            let deck = ledge(0.0, 0.65, lot.half.x * 0.94, 0.65);
            self.block(deck, z - 0.2, z, Shape::Box, wood, [0.80; 3], 9);
            let rail = ledge(0.0, 1.24, lot.half.x * 0.94, 0.06);
            self.block(rail, z, z + 0.95, Shape::Balustrade, wood, [0.86; 3], 10);
            for along in [-0.86f32, 0.86] {
                let foot = ledge(along * lot.half.x, 0.6, 0.09, 0.5);
                self.block(foot, z - 1.0, z - 0.1, Shape::Box, wood, [0.7; 3], 11);
            }
        }
        if dice.unit() < 0.28 {
            // Carpets and washing over the edge.
            let cloth = dice.pick(&self.city.plan.style.cloth);
            let long = dice.range(1.6, 3.4);
            let hang = ledge(
                dice.range(-0.5, 0.5) * lot.half.x,
                0.4,
                dice.range(0.6, 1.2),
                0.05,
            );
            let m = Material::Canvas;
            self.block(hang, rim - long, rim + 0.3, Shape::Box, m, cloth, 10);
        }
    }

    fn streets_of_yeddaw(&mut self, town: &Slots) {
        for (i, (pts, half)) in town.streets.iter().enumerate() {
            let line = Course::new(pts);
            let rock = half + HOUSE_M;
            let mut s = 11.0;
            let mut k = 0;
            while s < line.length() - 11.0 {
                let mut dice = Dice::at(self.world, line.point(s), 0x4BA2);
                let (p, x) = (line.point(s), line.along(s));
                let n = x.perp();
                let across = |off: f32, hx: f32, hy: f32| Lot {
                    c: p + n * off,
                    half: Vec2::new(hx, hy),
                    yaw: n.y.atan2(n.x),
                };
                // Only where there is rock on both sides.
                let whole = [-1.0f32, 1.0]
                    .iter()
                    .all(|side| town.street(p + n * side * rock) > HOUSE_M - 0.6);
                let long = i == 0;
                if long {
                    let side = if k % 2 == 0 { 1.0 } else { -1.0 };
                    if town.street(p + n * side * (half + 1.0)) > 0.5 {
                        self.lamp(p + n * side * (half - 1.1), 3.8);
                    }
                }
                if !whole {
                    // Left open: something meets it here.
                } else if long && k % 5 == 3 {
                    self.stone_bridge(across(0.0, rock + 1.2, 1.9));
                } else if !long && k % 5 == 2 {
                    // A slab from field to field.
                    let z = self.fields(p) + 0.35;
                    let slab = across(0.0, rock + 1.2, 1.3);
                    self.block(slab, z - 0.6, z, Shape::Box, STONE, CLAY, 7);
                } else if dice.unit() < if long { 0.30 } else { 0.55 } {
                    // Cloth stretched from wall to wall for shade.
                    let z = self.fields(p) - dice.range(2.5, 6.5);
                    let cloth = dice.pick(&self.city.plan.style.cloth);
                    let sheet = across(0.0, *half + 0.1, dice.range(1.2, 2.6));
                    let m = Material::Canvas;
                    self.block(sheet, z - 0.05, z + 0.05, Shape::Box, m, cloth, 9);
                }
                if long && dice.unit() < 0.4 {
                    let side = if dice.unit() < 0.5 { 1.0 } else { -1.0 };
                    let at = p + x * 6.0 + n * side * (half - 3.1);
                    if town.street(at + n * side * 4.0) > 0.0 {
                        // Its counter to the middle of the street.
                        let turn = if side > 0.0 { 0.0 } else { TAU * 0.5 };
                        self.stall(at, n.y.atan2(n.x) - FRAC_PI_2 + turn);
                    }
                }
                s += if long { 24.0 } else { 17.0 };
                k += 1;
            }
        }
    }

    /// An arch from field to field, with a wall on both sides.
    fn stone_bridge(&mut self, lot: Lot) {
        let top = self.fields(lot.c) + 0.4;
        let high = lot.half.x;
        self.block(
            lot,
            top - 0.9 - high,
            top - 0.9,
            Shape::Arch,
            STONE,
            CLAY,
            6,
        );
        let deck = Lot {
            half: lot.half + Vec2::new(1.2, 0.25),
            ..lot
        };
        self.block(deck, top - 0.9, top, Shape::Box, STONE, IVORY, 6);
        for side in [-1.0f32, 1.0] {
            let y = Vec2::from_angle(lot.yaw).perp();
            let rail = Lot {
                c: lot.c + y * side * (lot.half.y + 0.05),
                half: Vec2::new(lot.half.x, 0.18),
                yaw: lot.yaw,
            };
            self.block(rail, top, top + 1.0, Shape::Balustrade, STONE, IVORY, 8);
        }
    }

    fn squares_of_yeddaw(&mut self, town: &Slots) {
        let long = &town.streets[0].0;
        let off_street = |p: Vec2| {
            long.windows(2)
                .map(|w| segment_distance(p, w[0], w[1]))
                .fold(f32::MAX, f32::min)
        };
        for (i, &(c, r)) in town.squares.iter().enumerate().skip(1) {
            let z = self.z(c);
            // A cistern under a roof on pillars, or a bed of trees.
            self.column(c, z - 1.0, z + 0.8, (7.0, 7.0), STONE, CLAY, 7);
            if i % 2 == 0 {
                let water = [0.10, 0.52, 1.9];
                self.column(c, z, z + 0.85, (6.2, 6.2), Material::Bronze, water, 8);
                self.arcade(c, 5.6, (z + 0.8, z + 6.4), 8, 0.35, IVORY, 7, |_| false);
                self.column(c, z + 6.4, z + 7.2, (6.4, 6.4), STONE, IVORY, 7);
                self.bulb(c, z + 7.2, 5.6, 6.6, Material::Bronze, BRONZE, 6);
            } else {
                self.column(
                    c,
                    z,
                    z + 0.9,
                    (6.3, 6.3),
                    Material::Crop,
                    [0.42, 0.56, 0.28],
                    8,
                );
                self.grove(c, z + 0.8, (0.0, 5.4), 9);
            }
            for (ring, rr) in [r - 4.6, r - 13.0].into_iter().enumerate() {
                if rr < 13.0 {
                    continue;
                }
                let n = (rr * TAU / 7.6) as usize;
                for k in 0..n {
                    let a = k as f32 / n as f32 * TAU;
                    let d = Vec2::from_angle(a);
                    let p = c + d * rr;
                    if off_street(p) < 7.0 || (town.street(p + d * 5.4) < -0.5 && ring == 0) {
                        continue;
                    }
                    self.stall(p, a + FRAC_PI_2);
                }
            }
        }
    }

    /// Gates where the ramps come up to the fields, and towers on watch around them.
    fn ways_in(&mut self, town: &Slots) {
        let banner = self.city.plan.style.banner;
        for [up, foot] in &town.ramps {
            let d = (*up - *foot).normalize();
            let z = self.z(*up);
            for side in [-1.0f32, 1.0] {
                let p = *up + d.perp() * side * 9.5;
                self.column(p, z - 1.5, z + 9.0, (2.9, 2.6), STONE, CLAY, 6);
                self.column(p, z + 9.0, z + 9.8, (3.1, 3.1), STONE, IVORY, 7);
                self.bulb(p, z + 9.8, 2.8, 5.0, Material::Bronze, BRONZE, 6);
                // Kerbs along the ramp, until there are houses.
                for k in 0..8 {
                    let at = |t: f32| {
                        let p = *up + (*foot - *up) * t + d.perp() * side * (6.0 + HOUSE_M + 1.6);
                        p.extend(self.z(p) + 0.9)
                    };
                    let (a, b) = (at(k as f32 / 15.0), at((k + 1) as f32 / 15.0));
                    self.sloped(a, b, 0.35, 1.8, Shape::Box, STONE, CLAY, 8);
                }
            }
            let gate = Lot {
                c: *up,
                half: Vec2::new(7.4, 1.2),
                yaw: d.y.atan2(d.x) + FRAC_PI_2,
            };
            self.block(gate, z + 5.4, z + 6.4, Shape::Box, STONE, IVORY, 7);
            let cloth = Lot {
                half: Vec2::new(2.4, 0.08),
                ..gate
            };
            self.block(
                cloth,
                z + 3.4,
                z + 5.5,
                Shape::Box,
                Material::Canvas,
                banner,
                8,
            );
            // Where those who come in are written down.
            let house = Lot {
                c: *up + d * 9.0 + d.perp() * 18.0,
                half: Vec2::new(5.0, 3.6),
                yaw: d.y.atan2(d.x) + FRAC_PI_2,
            };
            let mut dice = Dice::at(self.world, house.c, 0x4BA3);
            self.house(house, 1, &mut dice);
        }
        for i in 0..10 {
            let p = Vec2::from_angle((i as f32 + 0.5) / 10.0 * TAU) * (FIELDS_M - 70.0);
            let z = self.z(p);
            self.tower(p, z - 2.0, z + 15.0, 4.4, CLAY);
        }
    }

    /// Halls of the scribes under one broad dome, that rises over the fields from the deepest place.
    fn grand_indicium(&mut self) {
        let o = Vec2::ZERO;
        let g = self.z(o);
        let around = |n: usize| (0..n).map(move |i| (i as f32 + 0.5) / n as f32 * TAU);
        for (i, r) in [101.0f32, 99.8, 98.6, 97.4].into_iter().enumerate() {
            let up = g + 0.45 + i as f32 * 0.45;
            self.column(o, g - 1.0, up, (r, r), STONE, IVORY, 7);
        }
        let floor = g + 1.8;
        // Two galleries of arches, one on the other, before walls with doors and lattices.
        let (one, two) = (floor + 9.0, floor + 17.0);
        self.arcade(o, 93.0, (floor, one), 60, 1.3, IVORY, 6, |_| false);
        self.column(o, one, one + 1.0, (95.6, 95.6), STONE, CLAY, 5);
        self.arcade(o, 88.0, (one + 1.0, two), 60, 1.1, IVORY, 6, |_| false);
        self.column(o, two, two + 1.2, (91.0, 91.0), STONE, CLAY, 5);
        self.column(o, floor, two, (82.0, 82.0), Material::OchrePlaster, CLAY, 5);
        for a in around(60) {
            for (z, high) in [(floor, 6.0), (one + 1.0, 4.4)] {
                let door = Lot {
                    c: Vec2::from_angle(a) * 81.9,
                    half: Vec2::new(1.9, 0.5),
                    yaw: a + FRAC_PI_2,
                };
                let dark = [0.32, 0.24, 0.17];
                self.block(door, z, z + high, Shape::Box, Material::Timber, dark, 9);
            }
        }
        for a in around(72) {
            let rail = Lot {
                c: Vec2::from_angle(a) * 90.0,
                half: Vec2::new(90.0 * TAU * 0.5 / 72.0, 0.2),
                yaw: a + FRAC_PI_2,
            };
            let z = two + 1.2;
            self.block(rail, z, z + 1.2, Shape::Balustrade, STONE, IVORY, 9);
        }
        // Ribs of teal tiles at the foot of the dome, windows between them, and a lantern.
        let foot = two + 1.2;
        self.column(o, foot, foot + 5.0, (81.0, 80.0), STONE, IVORY, 5);
        self.column(
            o,
            foot + 3.0,
            foot + 4.4,
            (81.2, 80.8),
            Material::StormRoof,
            TEAL,
            6,
        );
        let top = g + 24.0 + 47.0;
        self.column(o, top - 1.6, top + 0.6, (11.0, 11.0), STONE, IVORY, 6);
        self.arcade(o, 9.0, (top + 0.6, top + 7.0), 10, 0.7, IVORY, 6, |_| false);
        let light = [1.0, 0.90, 0.72];
        self.column(
            o,
            top,
            top + 6.0,
            (7.6, 7.6),
            Material::StormlightGlass,
            light,
            6,
        );
        self.column(o, top + 7.0, top + 7.9, (10.2, 10.2), STONE, IVORY, 6);
        self.bulb(o, top + 7.9, 9.0, 13.0, Material::Bronze, BRONZE, 5);
        for a in around(8) {
            let p = Vec2::from_angle(a) * 93.0;
            self.column(p, g, two + 9.0, (7.6, 7.0), STONE, IVORY, 5);
            let tiles = (two + 6.4, two + 8.2);
            self.column(
                p,
                tiles.0,
                tiles.1,
                (7.3, 7.3),
                Material::StormRoof,
                TEAL,
                7,
            );
            self.column(p, two + 9.0, two + 9.9, (7.8, 7.8), STONE, CLAY, 6);
            self.bulb(p, two + 9.9, 7.4, 12.0, Material::Bronze, BRONZE, 5);
        }
        for (i, a) in around(36).enumerate() {
            let d = Vec2::from_angle(a);
            if i % 3 == 1 {
                let bed = d * 121.0;
                self.column(bed, g - 1.0, g + 0.7, (5.0, 5.0), STONE, CLAY, 8);
                let green = [0.42, 0.56, 0.28];
                self.column(bed, g, g + 0.8, (4.4, 4.4), Material::Crop, green, 9);
                self.grove(bed, g + 0.7, (0.0, 3.6), 5);
            } else {
                self.lamp(d * 112.0, 4.4);
            }
        }
    }
}
