//! Rall Elorim: the roof of rock, the reservoir with the temple over its Oathgate, canals with their
//! bridges, the palace of the Triumvirate, and houses cut into the rock face at the back.

use super::parts::Tint;
use super::*;
use crate::rall_ground::*;

const HONEY: Tint = [0.96, 0.86, 0.64];
const WORN: Tint = [0.72, 0.70, 0.66];
const GOLD: Tint = [1.0, 0.78, 0.30];
const ROCK: Tint = [0.80, 0.70, 0.56];
const STONE: Material = Material::PaleLimestone;
const F: f32 = FLOOR_Z;
/// Roads out from the reservoir and over the ring canal: direction in degrees and half the width.
const ROADS: [(f32, f32); 6] = [
    (156.0, 7.0),
    (204.0, 7.0),
    (105.0, 4.4),
    (255.0, 4.4),
    (40.0, 4.4),
    (320.0, 4.4),
];
/// Where the palace stands, and the ends of its forecourt.
const PALACE: Vec2 = Vec2::new(545.0, 0.0);

impl Builder<'_> {
    pub(super) fn rall(&mut self) {
        self.put(
            Vec3::new(0.0, 0.0, F + ROOF_MID_M),
            Quat::IDENTITY,
            Vec3::new(ROOF_M, ROOF_M, ROOF_HALF_M),
            Shape::Overhang,
            Material::FieldStone,
            ROCK,
            3,
        );
        self.reservoir();
        self.temple_of_the_one();
        self.canals();
        self.triumvirate();
        self.rock_houses();
        self.market_squares();
    }

    /// Stone edge along a line, except where other water opens on it. `left` tells on which side the
    /// land is.
    fn canal_edge(&mut self, line: &[Vec2], left: bool) {
        for w in line.windows(2) {
            let d = w[1] - w[0];
            let n = d.normalize().perp() * if left { 1.0 } else { -1.0 };
            let mid = (w[0] + w[1]) * 0.5;
            if water(mid + n * 0.8) > 0.0 {
                continue;
            }
            let edge = Lot {
                c: mid + n * 0.35,
                half: Vec2::new(d.length() * 0.5 + 0.12, 0.75),
                yaw: d.to_angle(),
            };
            self.block(edge, WATER_Z - 1.0, F + 0.45, Shape::Box, STONE, WORN, 8);
        }
    }

    fn round_quay(&mut self, c: Vec2, r: f32, outside: bool) {
        let n = (r * TAU / 6.5) as usize;
        let line: Vec<Vec2> = (0..=n)
            .map(|i| c + Vec2::from_angle(i as f32 / n as f32 * TAU) * r)
            .collect();
        // Anticlockwise, so the middle is on the left.
        self.canal_edge(&line, !outside);
    }

    fn reservoir(&mut self) {
        self.round_quay(RESERVOIR, RESERVOIR_M, true);
        let n = 72;
        for i in 0..n {
            let a = (i as f32 + 0.5) / n as f32 * TAU;
            let d = Vec2::from_angle(a);
            let p = RESERVOIR + d * (RESERVOIR_M + 1.6);
            if water(p) > -1.0 {
                continue;
            }
            let rail = Lot {
                c: p,
                half: Vec2::new(5.6, 0.2),
                yaw: a + FRAC_PI_2,
            };
            let on_bridge = d.perp_dot(toward(ROADS[0].0)).abs() < 0.055 && d.x < 0.0;
            if !on_bridge {
                self.block(rail, F, F + 1.15, Shape::Balustrade, STONE, HONEY, 9);
            }
            if i % 3 == 0 {
                self.lamp(RESERVOIR + d * (RESERVOIR_M + 5.0), 4.6);
            }
        }
        // The bridge of stone to the temple.
        let d = toward(ROADS[0].0);
        let (from, to) = (PLATFORM_M - 1.0, RESERVOIR_M + 2.0);
        let bays = 5;
        let long = (to - from) / bays as f32;
        let deck = F + 3.0;
        for i in 0..bays {
            let bay = Lot {
                c: RESERVOIR + d * (from + (i as f32 + 0.5) * long),
                half: Vec2::new(long * 0.5, 3.4),
                yaw: d.to_angle(),
            };
            self.block(
                bay,
                deck - 0.6 - long * 0.5,
                deck - 0.6,
                Shape::Arch,
                STONE,
                WORN,
                6,
            );
            let top = Lot {
                half: Vec2::new(long * 0.5 + 0.05, 3.7),
                ..bay
            };
            self.block(top, deck - 0.6, deck, Shape::Box, STONE, WORN, 6);
            for side in [-1.0f32, 1.0] {
                let rail = Lot {
                    c: bay.c + d.perp() * side * 3.4,
                    half: Vec2::new(long * 0.5, 0.2),
                    yaw: bay.yaw,
                };
                self.block(rail, deck, deck + 1.1, Shape::Balustrade, STONE, WORN, 8);
                let post = bay.c + d.perp() * side * 3.4 + d * long * 0.5;
                self.column(post, deck, deck + 3.4, (0.4, 0.3), STONE, WORN, 9);
                let glow = Vec3::new(0.42, 0.42, 0.55);
                let light = [1.0, 0.86, 0.62];
                let at = post.extend(deck + 3.8);
                let m = Material::StormlightGlass;
                self.put(at, Quat::IDENTITY, glow, Shape::Rock, m, light, 9);
            }
        }
        for (r, way) in [(from, -1.0f32), (to, 1.0)] {
            for k in 0..8 {
                let step = Lot {
                    c: RESERVOIR + d * (r + way * (0.3 + k as f32 * 0.6)),
                    half: Vec2::new(0.32, 3.4),
                    yaw: d.to_angle(),
                };
                let z = deck - (k + 1) as f32 * 0.34;
                self.block(step, F - 1.0, z, Shape::Box, STONE, WORN, 9);
            }
        }
    }

    /// Old and weathered, on the round platform in the middle, with the Oathgate under it.
    fn temple_of_the_one(&mut self) {
        let c = RESERVOIR;
        let crem = Material::CremStone;
        let dark = Material::DarkAshlar;
        self.round_quay(c, PLATFORM_M, false);
        self.column(c, WATER_Z - 2.0, F + 0.4, (41.0, 40.4), STONE, WORN, 6);
        self.column(c, F, F + 0.5, (36.0, 36.0), dark, [0.60, 0.68, 0.74], 7);
        self.column(c, F, F + 0.6, (33.0, 33.0), STONE, WORN, 7);
        for k in 0..5 {
            let r = 25.0 - k as f32 * 0.9;
            let z = F + 1.0 + k as f32 * 0.42;
            self.column(c, F, z, (r, r), STONE, WORN, 8);
        }
        let floor = F + 2.7;
        self.column(c, floor, floor + 12.5, (13.0, 12.6), crem, WORN, 5);
        for i in 0..16 {
            let a = (i as f32 + 0.5) / 16.0 * TAU;
            let d = Vec2::from_angle(a);
            let mut dice = Dice::at(self.world, c + d * 18.0, 0x4BB1);
            let p = c + d * 18.6;
            // Some of the pillars have lost their heads to the years.
            let high = if i % 5 == 3 {
                dice.range(4.0, 8.0)
            } else {
                11.4
            };
            self.column(p, floor, floor + high, (1.15, 0.95), STONE, WORN, 7);
            if high > 11.0 {
                self.column(p, floor + 11.0, floor + 11.8, (1.5, 1.5), STONE, WORN, 9);
            } else {
                let drum = Vec3::new(1.4, 1.1, 0.9);
                let at = (c + d * 22.0).extend(floor);
                self.put(
                    at,
                    Quat::from_rotation_z(a * 3.0),
                    drum,
                    Shape::Rock,
                    STONE,
                    WORN,
                    9,
                );
            }
        }
        self.column(c, floor + 11.8, floor + 13.2, (20.2, 20.2), STONE, WORN, 5);
        self.column(c, floor + 13.2, floor + 17.6, (13.4, 13.0), crem, WORN, 6);
        self.column(c, floor + 17.6, floor + 18.4, (13.9, 13.9), STONE, WORN, 6);
        let dome = Lot {
            c,
            half: Vec2::splat(13.0),
            yaw: 0.0,
        };
        let old = [0.86, 0.74, 0.44];
        let bronze = Material::Bronze;
        self.block(
            dome,
            floor + 18.4,
            floor + 29.0,
            Shape::Cupola,
            bronze,
            old,
            4,
        );
        self.column(c, floor + 28.6, floor + 34.0, (0.7, 0.06), bronze, old, 6);
        let door = Lot {
            c: c + toward(ROADS[0].0) * 12.7,
            half: Vec2::new(0.6, 2.0),
            yaw: toward(ROADS[0].0).to_angle(),
        };
        let oak = [0.36, 0.27, 0.20];
        self.block(
            door,
            floor,
            floor + 6.0,
            Shape::Box,
            Material::Timber,
            oak,
            8,
        );
        for i in 0..10 {
            self.lamp(
                c + Vec2::from_angle((i as f32 + 0.5) / 10.0 * TAU) * 34.5,
                3.6,
            );
        }
    }

    /// A humped bridge over a canal at `p`, across it along `d`.
    fn canal_bridge(&mut self, p: Vec2, d: Vec2, half: f32) {
        let span = CANAL_HALF_M + 1.4;
        let top = F + 1.9;
        let at = |s: f32, x: f32, y: f32| Lot {
            c: p + d * s,
            half: Vec2::new(x, y),
            yaw: d.to_angle(),
        };
        let arch = at(0.0, span, half);
        self.block(
            arch,
            top - 0.4 - span,
            top - 0.4,
            Shape::Arch,
            STONE,
            WORN,
            7,
        );
        let deck = at(0.0, span, half + 0.25);
        self.block(deck, top - 0.4, top, Shape::Box, STONE, HONEY, 7);
        for way in [-1.0f32, 1.0] {
            let a = (p + d * way * (span - 0.1)).extend(top);
            let b = (p + d * way * (span + 6.0)).extend(F + 0.1);
            self.sloped(a, b, half, 1.6, Shape::Box, STONE, WORN, 7);
            let rail = Lot {
                c: p + d.perp() * way * (half + 0.05),
                half: Vec2::new(span, 0.18),
                yaw: d.to_angle(),
            };
            self.block(rail, top, top + 1.0, Shape::Balustrade, STONE, HONEY, 9);
        }
    }

    fn canals(&mut self) {
        let ring = |a: f32| RESERVOIR + toward(a) * RING_M;
        self.round_quay(RESERVOIR, RING_M - CANAL_HALF_M, false);
        self.round_quay(RESERVOIR, RING_M + CANAL_HALF_M, true);
        for i in [0, FALLS.len() - 1] {
            self.round_quay(fall_foot(i), 24.0, true);
        }
        for (deg, half) in ROADS {
            self.canal_bridge(ring(deg), toward(deg), half);
        }
        // The avenue to the palace.
        self.canal_bridge(Vec2::new(RESERVOIR.x + RING_M, 0.0), Vec2::X, 13.0);
        for (i, (deg, long)) in CANALS.into_iter().enumerate() {
            let d = toward(deg);
            let long = long.min(1_010.0);
            for side in [-1.0f32, 1.0] {
                let n = ((long - RESERVOIR_M) / 9.0) as usize;
                let at = |k: usize| {
                    let s = RESERVOIR_M + (long - RESERVOIR_M) * k as f32 / n as f32;
                    RESERVOIR + d * s + d.perp() * side * CANAL_HALF_M
                };
                let line: Vec<Vec2> = (0..=n).map(at).collect();
                self.canal_edge(&line, side > 0.0);
                // The quays of the canal go on over the ring canal.
                let off = d.perp() * side * (CANAL_HALF_M + 4.4);
                self.canal_bridge(
                    RESERVOIR + d * (RING_M * RING_M - 88.0).sqrt() + off,
                    d,
                    3.0,
                );
                for k in (2..n).step_by(4) {
                    let p = at(k) + d.perp() * side * 1.6;
                    if water(p) < -1.0 {
                        self.lamp(p, 4.0);
                    }
                }
            }
            // The streets around the middle, and more of them farther out.
            for r in [
                RESERVOIR_M + 9.0,
                RING_M - 9.4,
                RING_M + 9.4,
                504.5,
                694.5,
                850.0,
            ] {
                if r < long - 6.0 && (r < 520.0 || i < 3) {
                    self.canal_bridge(RESERVOIR + d * r, d.perp(), 3.4);
                }
            }
            for k in 0..(long / 70.0) as usize {
                let mut dice = Dice::at(self.world, d * (k as f32 + 3.0) * 70.0, 0x4BB2);
                let s = 175.0 + k as f32 * 70.0 + dice.range(0.0, 40.0);
                if s < long - 30.0 && (s - RING_M).abs() > 30.0 {
                    self.boat(RESERVOIR + d * s, d.to_angle(), &mut dice);
                }
            }
        }
        for k in 0..22 {
            let a = k as f32 / 22.0 * 360.0 + 5.0;
            let mut dice = Dice::at(self.world, toward(a) * RING_M, 0x4BB3);
            let near = |b: f32| ((a - b + 540.0).rem_euclid(360.0) - 180.0).abs() < 6.0;
            let bridge = ROADS.iter().chain(&CANALS).any(|r| near(r.0)) || near(0.0);
            if !bridge && dice.unit() < 0.7 {
                self.boat(ring(a), (a + 90.0).to_radians(), &mut dice);
            }
            for r in [RING_M - 6.8, RING_M + 6.8] {
                let p = RESERVOIR + toward(a) * r;
                if !bridge && water(p) < -1.0 {
                    self.lamp(p, 4.0);
                }
            }
        }
        for k in 0..7 {
            let p = RESERVOIR + toward(60.0 + k as f32 * 43.0) * (72.0 + 9.0 * (k % 3) as f32);
            let mut dice = Dice::at(self.world, p, 0x4BB4);
            let yaw = dice.range(0.0, TAU);
            self.boat(p, yaw, &mut dice);
        }
    }

    /// A small boat with an awning over its middle, or a load.
    fn boat(&mut self, p: Vec2, yaw: f32, dice: &mut Dice) {
        let beam = 1.05;
        let half = Vec3::new(dice.range(3.2, 4.6), beam, 0.75);
        let turn = if dice.unit() < 0.5 { 0.0 } else { TAU * 0.5 };
        let off = Vec2::from_angle(yaw).perp() * dice.range(-1.6, 1.6);
        let rot = Quat::from_rotation_z(yaw + turn);
        let at = (p + off).extend(WATER_Z + 0.32);
        let wood = dice.pick(&[[0.66, 0.46, 0.30], [0.42, 0.32, 0.26], [0.80, 0.60, 0.30]]);
        self.put(at, rot, half, Shape::Hull, Material::Timber, wood, 9);
        let load = Lot {
            c: p + off,
            half: Vec2::new(half.x * 0.36, beam * 0.72),
            yaw,
        };
        let cloth = dice.pick(&[[0.90, 0.70, 0.26], [0.70, 0.24, 0.20], [0.92, 0.88, 0.76]]);
        let z = WATER_Z + 0.9;
        if dice.unit() < 0.5 {
            let m = Material::Canvas;
            self.block(load, z + 1.3, z + 1.9, Shape::GableRoof, m, cloth, 10);
            for s in [-0.9f32, 0.9] {
                let post = load.c + Vec2::from_angle(yaw) * load.half.x * s;
                let m = Material::Timber;
                self.column(post, z - 0.4, z + 1.7, (0.06, 0.06), m, wood, 11);
            }
        } else {
            self.block(
                load,
                z - 0.4,
                z + 0.5,
                Shape::Box,
                Material::Canvas,
                cloth,
                10,
            );
        }
    }

    /// Seat of the three who rule Iri, under the deepest part of the roof: three towers over long wings
    /// that stand against the rock.
    fn triumvirate(&mut self) {
        let at = |x: f32, y: f32, hx: f32, hy: f32| Lot {
            c: PALACE + Vec2::new(x, y),
            half: Vec2::new(hy, hx),
            yaw: -FRAC_PI_2,
        };
        let front = Material::Facade;
        // Three terraces, one behind the other.
        for (x0, y, z, tint) in [
            (-128.0, 98.0, 1.6, WORN),
            (-96.0, 92.0, 4.4, HONEY),
            (-66.0, 86.0, 7.4, HONEY),
        ] {
            let lot = at((x0 + 100.0) * 0.5, 0.0, (100.0 - x0) * 0.5, y);
            self.block(lot, F - 2.0, F + z, Shape::Box, STONE, tint, 5);
            let edge = |side: f32| at(x0 + 0.4, side * (y + 13.0) * 0.5, 0.25, (y - 13.0) * 0.5);
            for side in [-1.0f32, 1.0] {
                let rail = edge(side);
                self.block(rail, F + z, F + z + 1.2, Shape::Balustrade, STONE, HONEY, 8);
            }
            let below = if z < 2.0 { 0.0 } else { z - 3.0 };
            let steps = ((z - below) / 0.3) as usize;
            for k in 0..steps {
                let step = at(x0 - 0.3 - k as f32 * 0.55, 0.0, 0.3, 12.6);
                let up = F + z - (k + 1) as f32 * 0.3;
                self.block(step, F - 1.0, up, Shape::Box, STONE, WORN, 9);
            }
        }
        let floor = F + 7.4;
        let hall = |b: &mut Self, lot: Lot, z0: f32, z1: f32, lod: u8| {
            b.block(lot, z0, z1, Shape::Box, front, HONEY, lod);
            let cornice = Lot {
                half: lot.half + 0.9,
                ..lot
            };
            b.block(cornice, z1, z1 + 1.2, Shape::Box, STONE, HONEY, lod + 1);
            let band = Lot {
                half: lot.half + 0.35,
                ..lot
            };
            b.block(
                band,
                z1 - 1.7,
                z1 - 0.9,
                Shape::Box,
                Material::Bronze,
                GOLD,
                lod + 2,
            );
        };
        hall(self, at(38.0, 0.0, 62.0, 84.0), floor, floor + 20.0, 4);
        hall(
            self,
            at(48.0, 0.0, 48.0, 70.0),
            floor + 21.2,
            floor + 38.0,
            4,
        );
        hall(
            self,
            at(56.0, 0.0, 38.0, 44.0),
            floor + 39.2,
            floor + 56.0,
            4,
        );
        // Pillars before the great hall.
        let (a, b) = (
            PALACE + Vec2::new(-32.0, -40.0),
            PALACE + Vec2::new(-32.0, 40.0),
        );
        self.colonnade(a, b, floor, floor + 17.0, 1.35, HONEY);
        let porch = at(-28.0, 0.0, 5.4, 42.0);
        self.block(
            porch,
            floor + 19.6,
            floor + 21.4,
            Shape::Box,
            STONE,
            HONEY,
            6,
        );
        for (x, y, up, r) in [
            (-14.0, -62.0, 84.0, 11.0),
            (22.0, 0.0, 112.0, 14.0),
            (-14.0, 62.0, 84.0, 11.0),
        ] {
            let p = PALACE + Vec2::new(x, y);
            self.column(p, floor, floor + up * 0.55, (r * 1.1, r), STONE, HONEY, 4);
            self.column(
                p,
                floor + up * 0.55,
                floor + up * 0.55 + 1.6,
                (r * 1.14, r * 1.14),
                Material::Bronze,
                GOLD,
                6,
            );
            self.column(
                p,
                floor + up * 0.55,
                floor + up * 0.86,
                (r * 0.9, r * 0.82),
                STONE,
                HONEY,
                4,
            );
            let (z0, z1) = (floor + up * 0.86, floor + up);
            self.column(p, z0, z0 + 1.2, (r * 1.02, r * 1.02), STONE, HONEY, 6);
            let bays = 10;
            self.arcade(p, r * 0.84, (z0 + 1.2, z1), bays, 0.7, HONEY, 6, |_| false);
            let light = [1.0, 0.84, 0.56];
            let core = r * 0.6;
            self.column(
                p,
                z0 + 1.2,
                z1 - 0.4,
                (core, core),
                Material::StormlightGlass,
                light,
                6,
            );
            self.column(p, z1, z1 + 1.1, (r * 0.96, r * 0.96), STONE, HONEY, 6);
            self.bulb(p, z1 + 1.1, r * 0.88, r * 1.45, Material::Bronze, GOLD, 4);
            // Slits all the way up, for the stairs.
            for k in 0..9 {
                let a = TAU * 0.5 + (k % 3) as f32 * 0.7 - 0.7;
                let slit = Lot {
                    c: p + Vec2::from_angle(a) * r * 1.02,
                    half: Vec2::new(0.45, 0.35),
                    yaw: a + FRAC_PI_2,
                };
                let z = floor + 6.0 + (k / 3) as f32 * 14.0;
                self.block(
                    slit,
                    z,
                    z + 4.0,
                    Shape::Box,
                    Material::StormlightGlass,
                    light,
                    8,
                );
            }
        }
        // Pools and lamps in the forecourt.
        for side in [-1.0f32, 1.0] {
            let pool = at(-81.0, side * 46.0, 9.0, 24.0);
            self.block(pool, F, F + 4.9, Shape::Box, STONE, WORN, 7);
            let water = at(-81.0, side * 46.0, 8.2, 23.2);
            let blue = [0.10, 0.52, 1.9];
            self.block(water, F, F + 5.0, Shape::Box, Material::Bronze, blue, 8);
            for k in 0..12 {
                let x = RESERVOIR_M + 30.0 + k as f32 * 21.0;
                let p = Vec2::new(RESERVOIR.x + x, side * 13.0);
                if water_clear(p) && p.x < PALACE.x - 140.0 {
                    self.lamp(p, 5.4);
                }
            }
        }
    }

    /// Fronts of houses that go back into the rock all along the alcove, in steps.
    fn rock_houses(&mut self) {
        let style = &self.city.plan.style;
        let (paints, wall) = (style.houses.clone(), style.front);
        let mut a = -84.0f32;
        while a < 84.0 {
            let mut dice = Dice::at(self.world, toward(a) * ALCOVE_M, 0x4BB5);
            let wide = dice.range(10.0, 19.0);
            let turn = (wide / 640.0).to_degrees();
            let d = toward(a + turn * 0.5);
            a += turn;
            // The palace has the middle to itself.
            if (d * 640.0).y.abs() < 104.0 {
                continue;
            }
            let room = headroom(d * 640.0).unwrap_or(0.0);
            let mut front = dice.range(616.0, 624.0);
            let mut z = F;
            let tiers = 1 + (dice.unit() * 3.4) as usize;
            for tier in 0..tiers {
                let storeys = 2.0 + (dice.unit() * 4.0).floor();
                let top = z + storeys * STOREY_M;
                if top - F > room - 24.0 {
                    break;
                }
                let depth = ALCOVE_M + 14.0 - front;
                let lot = Lot {
                    c: d * (front + depth * 0.5),
                    half: Vec2::new(wide * 0.5 + 0.1, depth * 0.5),
                    yaw: d.to_angle() - FRAC_PI_2,
                };
                let tone = dice.range(0.88, 1.06);
                let paint = dice.pick(&paints).map(|c| c * tone);
                self.block(
                    lot,
                    z - 1.0,
                    top,
                    Shape::Box,
                    wall,
                    paint,
                    if tier == 0 { 7 } else { 6 },
                );
                let lid = Lot {
                    half: lot.half + 0.3,
                    ..lot
                };
                self.block(lid, top, top + 0.7, Shape::Box, STONE, WORN, 8);
                if dice.unit() < 0.4 {
                    let p = d * (front + 1.4) + d.perp() * wide * 0.3;
                    let glow = Vec3::new(0.4, 0.4, 0.55);
                    let light = [1.0, 0.86, 0.62];
                    let m = Material::StormlightGlass;
                    self.put(
                        p.extend(top + 1.6),
                        Quat::IDENTITY,
                        glow,
                        Shape::Rock,
                        m,
                        light,
                        9,
                    );
                }
                z = top + 0.6;
                front += dice.range(4.0, 8.0);
            }
        }
    }

    fn market_squares(&mut self) {
        for (deg, r, wide) in [
            (156.0f32, 560.0f32, 30.0f32),
            (204.0, 560.0, 30.0),
            (105.0, 500.0, 26.0),
            (255.0, 500.0, 26.0),
            (40.0, 400.0, 24.0),
            (320.0, 400.0, 24.0),
        ] {
            let c = RESERVOIR + toward(deg) * r;
            let market = wide > 28.0;
            if market {
                self.column(c, F - 1.0, F + 0.9, (6.0, 6.0), STONE, WORN, 7);
                let blue = [0.10, 0.52, 1.9];
                self.column(c, F, F + 0.95, (5.2, 5.2), Material::Bronze, blue, 8);
                self.column(c, F, F + 5.0, (1.0, 0.7), STONE, HONEY, 8);
                self.bulb(c, F + 5.0, 1.5, 2.6, Material::Bronze, GOLD, 8);
            } else {
                self.column(c, F - 1.0, F + 0.8, (11.6, 11.6), STONE, WORN, 7);
                let green = [0.42, 0.56, 0.28];
                self.column(c, F, F + 0.9, (10.8, 10.8), Material::Crop, green, 8);
                self.grove(c, F + 0.8, (0.0, 9.5), 14);
            }
            let n = (wide * 0.62) as usize;
            for k in 0..n {
                let a = (k as f32 + 0.5) / n as f32 * TAU;
                let d = Vec2::from_angle(a);
                // Clear of the road through the square.
                if d.perp_dot(toward(deg)).abs() * (wide - 7.0) < 11.0 {
                    self.lamp(c + d * (wide - 3.0), 4.0);
                } else {
                    self.stall(c + d * (wide - 6.0), a + FRAC_PI_2);
                }
            }
        }
    }
}

fn water_clear(p: Vec2) -> bool {
    water(p) < -1.0
}
