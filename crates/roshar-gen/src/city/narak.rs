//! Narak, on the plateaus of `narak_ground`: what is left of Stormseat under thousands of years of crem, and what the
//! coalition has built among it: barracks, stores, a wall against the storms, bridges, and a post on top of the old
//! tower. That much is from Rhythm of War and Wind and Truth; how it all looks is ours.

use std::f32::consts::PI;

use super::{parts::BRONZE, *};
use crate::narak_ground::{self as plateaus, ARCS, FOUR, PRIME, RAYS, SPIRE, THREE, TWO};

const DARK: Material = Material::DarkAshlar;
const CREM: Material = Material::CremStone;
/// Old walls under their crem.
const OLD: [f32; 3] = [0.74, 0.70, 0.64];
const NEW: [f32; 3] = [1.30, 1.28, 1.26];
/// Halfway up the wall in the east.
const WALL_R: f32 = 474.0;

#[derive(Clone, Copy, PartialEq)]
enum Quarter {
    Ruins,
    Barracks,
    Stores,
    Market,
}

impl Builder<'_> {
    pub(super) fn narak(&mut self) {
        self.gate_plateau();
        self.spans();
        for (c, r) in [THREE, FOUR] {
            self.garrison(c, r);
        }
        self.crescent();
        self.old_tower();
        self.storm_wall();
    }

    /// Between two rims: a level way on arches that spring from both cliffs.
    fn span_over(&mut self, from: Vec2, to: Vec2, half: f32) {
        let (d, n) = ((to - from).normalize(), 5);
        let (a, b) = (self.z(from), self.z(to));
        let deck = a.max(b) + 0.45;
        let long = from.distance(to);
        let way = Lot {
            c: (from + to) * 0.5,
            half: Vec2::new(long * 0.5 + 1.5, half),
            yaw: d.to_angle(),
        };
        self.block(way, deck - 1.1, deck, Shape::Box, DARK, NEW, 5);
        for side in [-1.0f32, 1.0] {
            let rail = Lot {
                c: way.c + d.perp() * side * (half - 0.3),
                half: Vec2::new(way.half.x, 0.32),
                ..way
            };
            self.block(rail, deck, deck + 1.05, Shape::Box, DARK, NEW, 8);
            for i in 0..=n {
                let p = from.lerp(to, i as f32 / n as f32) + d.perp() * side * (half - 0.3);
                let post = Lot {
                    c: p,
                    half: Vec2::splat(0.5),
                    yaw: way.yaw,
                };
                self.block(post, deck, deck + 1.6, Shape::Box, DARK, NEW, 9);
            }
            // Struts from the cliffs, bent twice.
            let y = d.perp() * side * half * 0.55;
            for (end, inwards) in [(from, d), (to, -d)] {
                let foot = end - inwards * 1.0;
                let points = [
                    (foot + y).extend(deck - 17.0),
                    (foot + inwards * long * 0.20 + y).extend(deck - 7.5),
                    (foot + inwards * long * 0.52 + y).extend(deck - 2.4),
                ];
                for pair in points.windows(2) {
                    self.sloped(pair[0], pair[1], 0.8, 2.4, Shape::Box, DARK, NEW, 6);
                }
            }
        }
    }

    fn spans(&mut self) {
        let rim = |(c, r): (Vec2, f32), to: Vec2| c + (to - c).normalize() * (r - 3.0);
        let (r0, _) = PRIME;
        self.span_over(
            plateaus::at(TWO.1 - 3.0, 0.0),
            plateaus::at(r0 + 3.0, 0.0),
            5.5,
        );
        for next in [THREE, FOUR] {
            self.span_over(rim(TWO, next.0), rim(next, TWO.0), 4.0);
        }
        // Where the road from the warcamps comes in.
        let mut p = Vec2::ZERO;
        while plateaus::edge(p) < 3.0 || p.x > -150.0 {
            p -= plateaus::ROAD;
        }
        while plateaus::edge(p) > 3.0 {
            p -= plateaus::ROAD;
        }
        self.span_over(p - plateaus::ROAD * (plateaus::MOAT_M + 9.0), p, 5.0);
        // From the crescent straight to the northern plateau.
        let from = FOUR.0 + Vec2::new(0.94, -0.34).normalize() * (FOUR.1 - 3.0);
        let mut to = from;
        while plateaus::edge(to) > 0.0 {
            to += Vec2::new(0.94, -0.34).normalize();
        }
        while plateaus::edge(to) < 3.0 && to.x < 200.0 {
            to += Vec2::new(0.94, -0.34).normalize();
        }
        self.span_over(from, to, 4.0);
    }

    /// Long houses of stone with their backs to the storms.
    fn long_house(&mut self, lot: Lot, storeys: f32, dice: &mut Dice) {
        let (lo, hi) = self.span(&lot);
        let eaves = hi + 0.2 + storeys * STOREY_M;
        let tone = dice.range(0.88, 1.06);
        let wall = dice.pick(&self.city.plan.style.houses).map(|c| c * tone);
        let roof = dice.pick(&self.city.plan.style.roofs);
        self.block(lot, lo - 1.0, eaves, Shape::Box, Material::Facade, wall, 7);
        let east = Vec2::from_angle(lot.yaw + FRAC_PI_2).x;
        let across = lot.half.x >= lot.half.y;
        let (half, yaw) = match across {
            true => (
                lot.half.yx(),
                lot.yaw + if east < 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 },
            ),
            false => (lot.half, lot.yaw),
        };
        let over = Lot {
            half: half + Vec2::new(0.6, 0.3),
            yaw,
            ..lot
        };
        let high = half.x * 0.62;
        self.block(
            over,
            eaves - 0.1,
            eaves + high,
            Shape::LeeRoof,
            CREM,
            roof,
            7,
        );
        for k in [-0.6f32, 0.55] {
            let c = lot.c + Vec2::from_angle(yaw).perp() * half.y * k
                - Vec2::from_angle(yaw) * half.x * 0.4;
            let flue = Lot {
                c,
                half: Vec2::splat(0.4),
                yaw,
            };
            let top = eaves + high + 0.8;
            self.block(
                flue,
                eaves,
                top,
                Shape::Box,
                Material::FieldStone,
                [0.7; 3],
                9,
            );
        }
    }

    fn gate_plateau(&mut self) {
        self.oathgate(Lot {
            c: TWO.0,
            half: Vec2::splat(28.0),
            yaw: FRAC_PI_2,
        });
        // A parapet with gaps where bridges come in.
        const N: usize = 56;
        let ways = [
            0.0f32,
            (THREE.0 - TWO.0).to_angle(),
            (FOUR.0 - TWO.0).to_angle(),
            2.60,
        ];
        for i in 0..N {
            let a = (i as f32 + 0.5) / N as f32 * TAU;
            if ways
                .iter()
                .any(|w| ((a - w) * 0.5).sin().abs() * 2.0 < 0.105)
            {
                continue;
            }
            let r = TWO.1 - 7.0;
            let lot = Lot {
                c: plateaus::at(r, a),
                half: Vec2::new(r * TAU / N as f32 * 0.5 + 0.1, 0.8),
                yaw: a + FRAC_PI_2,
            };
            let (lo, hi) = self.span(&lot);
            self.block(lot, lo - 1.0, hi + 2.4, Shape::Box, DARK, NEW, 6);
            let tooth = Lot {
                half: Vec2::new(lot.half.x * 0.55, 0.8),
                ..lot
            };
            self.block(tooth, hi + 2.4, hi + 3.3, Shape::Box, DARK, NEW, 8);
        }
        for (i, a) in [0.42f32, 0.80, 1.16, -0.42, -0.85, -1.3, 1.95, 3.6]
            .into_iter()
            .enumerate()
        {
            let mut dice = Dice(hash2(0xA301, i as i64, 0));
            let lot = Lot {
                c: plateaus::at(86.0, a),
                half: Vec2::new(11.0, 5.0),
                yaw: a + FRAC_PI_2,
            };
            self.long_house(lot, 1.0 + (i % 2) as f32, &mut dice);
        }
        for k in 0..12 {
            let a = (k as f32 + 0.5) / 12.0 * TAU;
            self.lamp(plateaus::at(48.0, a), 5.0);
        }
        let blue = self.city.plan.style.banner;
        for a in [0.13f32, -0.13, 1.30, 1.58, -2.15, -2.41] {
            self.banner(plateaus::at(101.0, a), a, 9.0, blue);
        }
    }

    /// Barracks in rows from north to south, two streets that cross, and tents in one of the quarters.
    fn garrison(&mut self, c: Vec2, r: f32) {
        let mut dice = Dice::at(self.world, c, 0xA302);
        for i in -6..=6i32 {
            for j in -3..=3i32 {
                if i == 0 || j == 0 {
                    continue;
                }
                let long = 13.0;
                let at = Vec2::new(
                    i as f32 * 15.0 - 3.0 * i.signum() as f32 + 1.0,
                    (j as f32 - 0.5 * j.signum() as f32) * 31.0 + 5.0 * j.signum() as f32,
                );
                let lot = Lot {
                    c: c + at,
                    half: Vec2::new(4.6, long),
                    yaw: dice.range(-0.02, 0.02),
                };
                let on_it = |p: Vec2| (p - c).length() < r - 7.0;
                if !lot.corners().into_iter().all(on_it) || at.length() < 27.0 {
                    continue;
                }
                if i < 0 && j > 0 {
                    let cloth = self.city.plan.style.cloth.clone();
                    for k in 0..3 {
                        let q = lot.c + Vec2::new(dice.range(-1.0, 1.0), k as f32 * 9.0 - 9.0);
                        let half = Vec3::new(3.6, 2.4, 1.6);
                        let tint = dice.pick(&cloth);
                        self.tent(q, dice.range(-0.1, 0.1), half, tint);
                    }
                    continue;
                }
                let storeys = if dice.unit() < 0.35 { 2.0 } else { 1.0 };
                self.long_house(lot, storeys, &mut dice);
            }
        }
        for k in 0..6 {
            let a = k as f32 / 6.0 * TAU + 0.4;
            self.stall(c + Vec2::from_angle(a) * 20.0, a + FRAC_PI_2);
        }
        self.banner(c, 0.0, 12.0, self.city.plan.style.banner);
    }

    fn crescent(&mut self) {
        use Quarter::*;
        let bands = [
            (ARCS[0].0 + ARCS[0].1, ARCS[1].0 - ARCS[1].1),
            (ARCS[1].0 + ARCS[1].1, ARCS[2].0 - ARCS[2].1),
            (ARCS[2].0 + ARCS[2].1, 453.0),
        ];
        let ends = [plateaus::PRIME_ENDS.0 + 0.03, plateaus::PRIME_ENDS.1 - 0.03];
        let mut cuts = vec![ends[0]];
        cuts.extend(RAYS.map(|(a, _)| a));
        cuts.push(ends[1]);
        let quarters = [
            [Ruins, Ruins, Stores, Barracks, Market, Ruins],
            [Ruins, Ruins, Barracks, Ruins, Barracks, Ruins],
            [Ruins, Barracks, Ruins, Barracks, Stores, Ruins],
        ];
        for (row, (r0, r1)) in bands.into_iter().enumerate() {
            for (k, side) in cuts.windows(2).enumerate() {
                let mut dice = Dice(hash2(0xA303, row as i64, k as i64));
                let kind = quarters[row][k];
                for (line, r) in [(0, r0 + 16.0), (1, r1 - 16.0)] {
                    let mut s = side[0] * r + 7.0;
                    while s < side[1] * r - 12.0 {
                        let half = match kind {
                            Ruins => dice.range(8.0, 14.0),
                            Market => 7.0,
                            _ => dice.range(10.0, 14.0),
                        };
                        let half = half.min((side[1] * r - 6.0 - s) * 0.5);
                        let a = (s + half) / r;
                        s += half * 2.0 + 4.0;
                        let c = plateaus::at(r, a);
                        if half < 5.0 || c.distance(SPIRE) < plateaus::SPIRE_PLACE_M + half {
                            continue;
                        }
                        let yaw = a + FRAC_PI_2;
                        match kind {
                            Ruins => self.crem_ruin(c, yaw, half, &mut dice),
                            Barracks => {
                                let lot = Lot {
                                    c,
                                    half: Vec2::new(half, 5.0),
                                    yaw,
                                };
                                let storeys = 1.0 + (dice.unit() * 2.4).floor();
                                self.long_house(lot, storeys, &mut dice);
                            }
                            Stores => self.store_yard(c, yaw, half, &mut dice),
                            Market => {
                                self.stall(c, yaw + if line == 0 { 0.0 } else { PI });
                                self.stall(c + Vec2::from_angle(a) * 9.0, yaw);
                            }
                        }
                    }
                }
            }
        }
        // Along the streets that lead out.
        for (k, (_, half)) in RAYS.iter().enumerate() {
            for r in [246.0, 340.0, 425.0] {
                let a = RAYS[k].0 + (half + 1.2) / r;
                let p = plateaus::at(r, a);
                if p.distance(SPIRE) > plateaus::SPIRE_PLACE_M {
                    self.lamp(p, 4.6);
                }
            }
        }
    }

    /// Rooms without roofs, half buried: crem has rounded and drowned the walls.
    fn crem_ruin(&mut self, c: Vec2, yaw: f32, half: f32, dice: &mut Dice) {
        let (x, y) = (Vec2::from_angle(yaw), Vec2::from_angle(yaw).perp());
        let deep = dice.range(6.5, 11.0);
        if dice.unit() < 0.16 {
            // A tower.
            let high = dice.range(12.0, 30.0);
            self.broken_tower(c, half.min(8.0), high, (CREM, OLD), dice);
        } else {
            let high = dice.range(3.0, 9.0);
            let corners = [
                c - x * half - y * deep,
                c + x * half - y * deep,
                c + x * half + y * deep,
                c - x * half + y * deep,
            ];
            for i in 0..4 {
                if dice.unit() < 0.88 {
                    let (a, b) = (corners[i], corners[(i + 1) % 4]);
                    self.stump(a, b, high, 0.95, (CREM, OLD), 7);
                }
            }
            if half > 10.0 {
                let t = x * dice.range(-0.3, 0.3) * half;
                self.stump(
                    c + t - y * deep,
                    c + t + y * deep,
                    high * 0.7,
                    0.8,
                    (CREM, OLD),
                    8,
                );
            }
        }
        // Crem has gathered in the lee of it.
        for _ in 0..3 {
            let p = c + x * dice.range(-half, half) - Vec2::X * dice.range(0.0, 6.0)
                + y * dice.range(-deep, deep);
            let r = dice.range(2.5, 6.0);
            let lump = Vec3::new(r * 1.5, r, r * dice.range(0.35, 0.6));
            let turn = Quat::from_rotation_z(dice.range(-0.4, 0.4));
            let at = p.extend(self.z(p) + lump.z * 0.1);
            self.put(at, turn, lump, Shape::Rock, CREM, OLD.map(|c| c * 1.08), 8);
        }
    }

    fn store_yard(&mut self, c: Vec2, yaw: f32, half: f32, dice: &mut Dice) {
        if dice.unit() < 0.45 {
            let lot = Lot {
                c,
                half: Vec2::new(half, 6.0),
                yaw,
            };
            return self.long_house(lot, 1.0, dice);
        }
        let x = Vec2::from_angle(yaw);
        let mut s = -half + 1.5;
        while s < half - 1.0 {
            for row in [-3.2f32, 0.0, 3.2] {
                let p = c + x * s + x.perp() * row;
                let z = self.z(p);
                if dice.unit() < 0.35 {
                    self.column(
                        p,
                        z - 0.2,
                        z + 1.2,
                        (0.55, 0.55),
                        Material::Timber,
                        [0.7; 3],
                        10,
                    );
                    continue;
                }
                let r = dice.range(0.7, 1.2);
                let box_ = Lot {
                    c: p,
                    half: Vec2::splat(r),
                    yaw: yaw + dice.range(-0.2, 0.2),
                };
                let tone = dice.range(0.7, 1.0);
                let high = z + r * dice.range(1.2, 2.0);
                self.block(
                    box_,
                    z - 0.2,
                    high,
                    Shape::Box,
                    Material::Timber,
                    [tone; 3],
                    10,
                );
            }
            s += 3.0;
        }
    }

    /// Where the Five once met: a tower thicker with crem than with stone, a stair around it, and now a post on top.
    fn old_tower(&mut self) {
        let z = self.z(SPIRE);
        let mut dice = Dice(0xA304);
        let rings = [
            (17.0, 15.6, -2.0, 11.0),
            (14.8, 13.2, 11.0, 26.0),
            (12.6, 11.4, 26.0, 40.0),
            (10.8, 9.8, 40.0, 53.0),
        ];
        for (i, (r0, r1, lo, hi)) in rings.into_iter().enumerate() {
            let tint = OLD.map(|c| c * (0.92 + 0.05 * i as f32));
            self.column(SPIRE, z + lo, z + hi, (r0, r1), CREM, tint, 4);
            let r = r1 + 0.6;
            self.column(SPIRE, z + hi - 1.1, z + hi, (r, r), DARK, NEW, 6);
        }
        // Crem has run down its eastern side.
        for _ in 0..34 {
            let (up, a) = (dice.range(0.0, 1.0), dice.range(-1.5, 1.5));
            let high = up * up * 40.0;
            let r = 16.0 - high * 0.13;
            let p = SPIRE + Vec2::from_angle(a) * r;
            let lump = Vec3::new(
                dice.range(2.0, 4.5),
                dice.range(2.0, 4.0),
                dice.range(4.0, 9.0),
            );
            let turn = Quat::from_rotation_z(a);
            self.put(
                p.extend(z + high),
                turn,
                lump,
                Shape::Rock,
                CREM,
                OLD.map(|c| c * 1.05),
                6,
            );
        }
        // A new stair winds up to the platform.
        const STEPS: usize = 150;
        for i in 0..STEPS {
            let t = i as f32 / STEPS as f32;
            let a = PI + t * TAU * 2.0;
            let high = z + 0.6 + t * 53.0;
            let r = match high - z {
                h if h < 11.0 => 17.6,
                h if h < 26.0 => 15.8,
                h if h < 40.0 => 13.6,
                _ => 11.8,
            };
            let step = Lot {
                c: SPIRE + Vec2::from_angle(a) * r,
                half: Vec2::new(1.5, 0.55),
                yaw: a,
            };
            self.block(
                step,
                high - 0.5,
                high,
                Shape::Box,
                Material::Timber,
                [0.8, 0.72, 0.6],
                8,
            );
        }
        let top = z + 53.0;
        self.column(
            SPIRE,
            top,
            top + 0.7,
            (13.4, 13.4),
            Material::Timber,
            [0.74, 0.66, 0.54],
            6,
        );
        for k in 0..20 {
            let a = k as f32 / 20.0 * TAU;
            let rail = Lot {
                c: SPIRE + Vec2::from_angle(a) * 12.9,
                half: Vec2::new(2.05, 0.12),
                yaw: a + FRAC_PI_2,
            };
            let wood = Material::Timber;
            self.block(
                rail,
                top + 0.7,
                top + 1.9,
                Shape::Box,
                wood,
                [0.7, 0.62, 0.5],
                9,
            );
        }
        let hut = Lot {
            c: SPIRE,
            half: Vec2::new(6.0, 6.0),
            yaw: 0.0,
        };
        let (wall, roof) = (
            self.city.plan.style.houses[0],
            self.city.plan.style.roofs[0],
        );
        let eaves = top + 0.7 + STOREY_M;
        self.block(hut, top + 0.6, eaves, Shape::Box, Material::Facade, wall, 6);
        let over = Lot {
            half: hut.half + 0.6,
            ..hut
        };
        self.block(
            over,
            eaves - 0.1,
            eaves + 4.0,
            Shape::LeeRoof,
            CREM,
            roof,
            6,
        );
        let rod = SPIRE + Vec2::new(-7.4, 0.0);
        self.column(
            rod,
            top,
            top + 17.0,
            (0.3, 0.14),
            Material::Bronze,
            BRONZE,
            6,
        );
        self.column(
            rod,
            top + 17.0,
            top + 18.2,
            (0.6, 0.1),
            Material::Bronze,
            BRONZE,
            7,
        );
    }

    /// Along the eastern rim, with rods that draw lightning away from the roofs.
    fn storm_wall(&mut self) {
        let (a0, a1) = (plateaus::PRIME_ENDS.0 + 0.05, plateaus::PRIME_ENDS.1 - 0.05);
        let n = ((a1 - a0) * WALL_R / 11.0).round() as usize;
        for i in 0..n {
            let a = a0 + (a1 - a0) * (i as f32 + 0.5) / n as f32;
            let half = (a1 - a0) * WALL_R / n as f32 * 0.5 + 0.15;
            // Lower where storms do not come from.
            let high = 6.0 + 5.0 * a.cos().max(0.0);
            let lot = Lot {
                c: plateaus::at(WALL_R, a),
                half: Vec2::new(half, 2.0),
                yaw: a + FRAC_PI_2,
            };
            let (lo, hi) = self.span(&lot);
            let top = hi + high;
            self.block(lot, lo - 2.0, top, Shape::Box, DARK, NEW, 5);
            let rim = Lot {
                c: plateaus::at(WALL_R + 1.6, a),
                half: Vec2::new(half, 0.4),
                ..lot
            };
            self.block(rim, top, top + 1.5, Shape::Box, DARK, NEW, 7);
            if i % 7 == 3 {
                self.column(lot.c, lo - 2.0, top + 4.5, (5.0, 4.6), DARK, NEW, 5);
                self.column(lot.c, top + 4.5, top + 5.4, (5.3, 5.3), DARK, NEW, 7);
                let metal = Material::Bronze;
                self.column(lot.c, top + 5.4, top + 21.0, (0.30, 0.14), metal, BRONZE, 6);
                self.column(lot.c, top + 21.0, top + 22.0, (0.6, 0.1), metal, BRONZE, 7);
            }
        }
    }
}
