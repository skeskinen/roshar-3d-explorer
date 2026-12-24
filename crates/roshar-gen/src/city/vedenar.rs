//! Vedenar: the palace on the upper terrace, the six garden terraces, one of them cleared for the
//! Oathgate, the bastions at the corners of the wall, and the harbour under the cliffs.

use std::f32::consts::FRAC_PI_3;

use super::parts::{BRONZE, Tint};
use super::*;
use crate::vedenar_ground::*;

const ROSE: Tint = [0.93, 0.78, 0.70];
const PLUM: Tint = [0.66, 0.42, 0.44];
const VERDIGRIS: Tint = [0.42, 0.88, 1.75];
const STONE: Material = Material::PaleLimestone;

impl Builder<'_> {
    pub(super) fn vedenar(&mut self) {
        self.veden_palace();
        self.grand_terraces();
        self.valhav_gate();
        self.lesser_gardens();
        self.bastions();
        self.docks();
        for i in 0..6 {
            let d = side(i);
            for (from, to) in [(150, 285), (480, 800)] {
                for r in (from..to).step_by(32) {
                    for flank in [-1.0f32, 1.0] {
                        self.lamp(HEART + d * r as f32 + d.perp() * flank * 8.0, 4.0);
                    }
                }
            }
        }
    }

    /// A six-sided body with its sides as those of the city, `a` from its middle to a side.
    fn hexagon(&mut self, c: Vec2, a: f32, z: (f32, f32), m: Material, tint: Tint, lod: u8) {
        for i in 0..3 {
            let d = side(i);
            let part = Lot {
                c,
                half: Vec2::new(a * (FRAC_PI_3 * 0.5).tan() + 0.02, a),
                yaw: d.to_angle() - FRAC_PI_2,
            };
            // Their tops overlap in the middle.
            self.block(part, z.0, z.1 + i as f32 * 0.02, Shape::Box, m, tint, lod);
        }
    }

    fn veden_palace(&mut self) {
        let g = LEVELS[2];
        self.hexagon(HEART, 118.0, (g - 2.0, g + 1.2), STONE, ROSE, 6);
        self.hexagon(HEART, 115.0, (g, g + 2.4), STONE, PALE, 6);
        let floor = g + 2.4;
        let front = Material::Facade;
        self.hexagon(HEART, 50.0, (floor, floor + 23.0), front, ROSE, 4);
        self.hexagon(HEART, 51.4, (floor + 23.0, floor + 24.4), STONE, PALE, 5);
        self.hexagon(HEART, 35.0, (floor + 24.0, floor + 38.0), front, ROSE, 4);
        self.hexagon(HEART, 36.2, (floor + 38.0, floor + 39.2), STONE, PALE, 5);
        // An open gallery under a dome gone green.
        let up = floor + 39.2;
        self.arcade(HEART, 25.0, (up, up + 10.0), 24, 1.2, PALE, 5, |_| false);
        self.column(HEART, up, up + 10.0, (20.5, 20.5), STONE, ROSE, 5);
        self.column(HEART, up + 10.0, up + 11.4, (27.0, 27.0), STONE, PALE, 5);
        let dome = Lot {
            c: HEART,
            half: Vec2::splat(25.0),
            yaw: 0.0,
        };
        let bronze = Material::Bronze;
        let top = up + 11.4 + 21.0;
        self.block(dome, up + 11.4, top, Shape::Cupola, bronze, VERDIGRIS, 4);
        self.column(HEART, top - 0.5, top + 9.0, (1.3, 0.1), bronze, BRONZE, 5);
        for i in 0..6 {
            // Wings towards the corners of the city, each with a round tower at its end.
            let d = corner(i);
            let wing = |out: f32, x: f32, y: f32| Lot {
                c: HEART + d * out,
                half: Vec2::new(x, y),
                yaw: d.to_angle(),
            };
            let eaves = floor + 16.5;
            self.block(
                wing(74.0, 26.0, 11.0),
                floor,
                eaves,
                Shape::Box,
                front,
                ROSE,
                4,
            );
            let cornice = wing(74.0, 26.6, 11.8);
            self.block(cornice, eaves, eaves + 0.9, Shape::Box, STONE, PALE, 7);
            let roof = wing(74.0, 26.4, 11.6);
            let slate = Material::StormRoof;
            self.block(
                roof,
                eaves + 0.9,
                eaves + 9.0,
                Shape::GableRoof,
                slate,
                PLUM,
                4,
            );
            let end = HEART + d * 103.0;
            self.column(end, floor - 1.0, floor + 27.0, (9.4, 8.6), STONE, ROSE, 4);
            self.column(
                end,
                floor + 27.0,
                floor + 28.4,
                (10.0, 10.0),
                STONE,
                PALE,
                6,
            );
            self.bulb(end, floor + 28.4, 8.8, 15.0, bronze, VERDIGRIS, 4);
            // Between them, a stair, pillars before the hall, and a garden court.
            let d = side(i);
            let at = |out: f32, x: f32, y: f32| Lot {
                c: HEART + d * out,
                half: Vec2::new(x, y),
                yaw: d.to_angle() - FRAC_PI_2,
            };
            for k in 0..8 {
                let step = at(118.6 + k as f32 * 0.7, 13.0, 0.4);
                let z = floor - (k + 1) as f32 * 0.27;
                self.block(step, g - 1.0, z, Shape::Box, STONE, PALE, 9);
            }
            let (a, b) = (at(60.0, 0.0, 0.0).c, d.perp() * 20.0);
            self.colonnade(a - b, a + b, floor, floor + 15.0, 1.1, PALE);
            let porch = at(55.0, 21.6, 6.6);
            self.block(
                porch,
                floor + 17.2,
                floor + 18.6,
                Shape::Box,
                STONE,
                ROSE,
                6,
            );
            for flank in [-1.0f32, 1.0] {
                let bed = HEART + d * 90.0 + d.perp() * flank * 17.0;
                self.grove(bed, floor, (0.0, 7.5), 9);
                let kerb = Lot {
                    c: bed,
                    half: Vec2::splat(8.6),
                    yaw: d.to_angle(),
                };
                self.block(kerb, g, floor + 0.35, Shape::Box, STONE, ROSE, 8);
                let green = Lot {
                    half: Vec2::splat(7.9),
                    ..kerb
                };
                let leaves = [0.42, 0.56, 0.28];
                self.block(green, g, floor + 0.4, Shape::Box, Material::Crop, leaves, 8);
            }
        }
    }

    /// Walls and railings of the round terraces, with stairs and a ramp to each, and gardens on top.
    fn grand_terraces(&mut self) {
        const PIECES: usize = 60;
        for i in 0..6 {
            let (c, top) = (garden(i), garden_z(i));
            let low = LEVELS[1];
            let r = GARDEN_M + 1.6;
            let stairs = |a: f32| {
                let off = |b: f32| (a - b + TAU * 1.5).rem_euclid(TAU) - TAU * 0.5;
                let out = side(i).to_angle();
                off(out).abs() < 0.075 || off(out + TAU * 0.5).abs() < 0.075
            };
            // The ramp climbs along the wall on one side.
            let from = side(i).to_angle() + 0.35;
            let long = if i == 0 { 1.9 } else { 1.0 };
            for k in 0..PIECES {
                let a = (k as f32 + 0.5) / PIECES as f32 * TAU;
                let d = Vec2::from_angle(a);
                let half = r * TAU * 0.5 / PIECES as f32 * 1.04;
                let wall = Lot {
                    c: c + d * r,
                    half: Vec2::new(half, 1.6),
                    yaw: a + FRAC_PI_2,
                };
                self.block(wall, low - 2.0, top + 0.1, Shape::Box, STONE, ROSE, 5);
                let band = Lot {
                    half: wall.half + Vec2::new(0.0, 0.3),
                    ..wall
                };
                self.block(band, top - 1.2, top - 0.6, Shape::Box, STONE, PALE, 8);
                let landing = (a - from - long + TAU * 1.5).rem_euclid(TAU) - TAU * 0.5;
                if !stairs(a) && landing.abs() > 0.06 {
                    let rail = Lot {
                        half: Vec2::new(half, 0.22),
                        ..wall
                    };
                    self.block(rail, top, top + 1.2, Shape::Balustrade, STONE, PALE, 9);
                }
            }
            let n = (long * 14.0) as usize;
            let point = |k: usize| {
                let t = k as f32 / n as f32;
                let p = c + Vec2::from_angle(from + long * t) * (r + 4.0);
                p.extend(low + 0.1 + (top - low) * t)
            };
            for k in 0..n {
                self.sloped(
                    point(k),
                    point(k + 1),
                    2.5,
                    top - low + 1.0,
                    Shape::Box,
                    STONE,
                    ROSE,
                    6,
                );
            }
            let treads = ((top - low) / STEP_M).ceil() as usize;
            for way in [-1.0f32, 1.0] {
                let d = side(i) * way;
                for k in 0..treads {
                    let step = Lot {
                        c: c + d * (r + 1.8 + k as f32 * 0.29),
                        half: Vec2::new(0.16, 5.0),
                        yaw: d.to_angle(),
                    };
                    let z = top - (top - low) * (k + 1) as f32 / (treads + 1) as f32;
                    self.block(step, low - 1.0, z, Shape::Box, STONE, PALE, 9);
                }
            }
            if i == 0 {
                continue;
            }
            // Water in the middle, beds around it, and a walk along the edge.
            self.beds(c, top, (15.0, 40.0, 69.0));
            self.column(c, top - 1.0, top + 0.5, (15.0, 15.0), STONE, ROSE, 7);
            let water = [0.10, 0.52, 1.9];
            self.column(c, top, top + 0.56, (13.6, 13.6), Material::Bronze, water, 7);
            self.arcade(c, 5.0, (top, top + 6.4), 6, 0.4, PALE, 7, |_| false);
            self.column(c, top + 6.4, top + 7.2, (5.8, 5.8), STONE, PALE, 7);
            self.bulb(c, top + 7.2, 5.0, 7.0, Material::Bronze, VERDIGRIS, 6);
            for k in 0..6 {
                let d = Vec2::from_angle(side(i).to_angle() + (k as f32 + 0.5) * FRAC_PI_3);
                self.grove(c + d * 43.0, top, (0.0, 15.0), 24);
                let path = Lot {
                    c: c + side(k) * 44.0,
                    half: Vec2::new(29.5, 2.4),
                    yaw: side(k).to_angle(),
                };
                self.block(path, top - 1.0, top + 0.44, Shape::Box, STONE, PALE, 8);
                self.lamp(c + d * 20.0, 3.6);
            }
        }
    }

    /// Round gardens on the streets to the corners, with a pavilion and a ring of trees.
    fn lesser_gardens(&mut self) {
        for i in 0..6 {
            let c = HEART + corner(i) * 738.0;
            let z = LEVELS[0];
            self.column(c, z - 1.0, z + 0.6, (9.5, 9.5), STONE, ROSE, 7);
            self.arcade(c, 7.0, (z + 0.6, z + 7.0), 8, 0.4, PALE, 7, |_| false);
            self.column(c, z + 7.0, z + 7.8, (7.8, 7.8), STONE, PALE, 7);
            self.bulb(c, z + 7.8, 6.8, 9.0, Material::Bronze, VERDIGRIS, 6);
            self.beds(c, z, (9.0, 24.0, 42.0));
            self.grove(c, z, (16.0, 39.0), 52);
            for way in [-1.0f32, 1.0] {
                let path = Lot {
                    c: c + corner(i) * way * 26.0,
                    half: Vec2::new(17.0, 2.4),
                    yaw: corner(i).to_angle(),
                };
                self.block(path, z - 1.0, z + 0.44, Shape::Box, STONE, PALE, 8);
            }
        }
    }

    /// Two rings of low plants with a path between them, out to the last radius.
    fn beds(&mut self, c: Vec2, z: f32, (inner, middle, outer): (f32, f32, f32)) {
        let green = [[0.42, 0.56, 0.28], [0.36, 0.50, 0.27]];
        let m = Material::Crop;
        for (r, up, m, tint) in [
            (outer + 0.5, 0.14, STONE, ROSE),
            (outer, 0.20, m, green[0]),
            (middle + 1.6, 0.26, STONE, PALE),
            (middle - 1.6, 0.32, m, green[1]),
            (inner + 3.0, 0.38, STONE, PALE),
        ] {
            self.column(c, z - 1.0, z + up, (r, r), m, tint, 7);
        }
    }

    /// Trees and bushes around `c`, on ground or a floor at `z`.
    pub(super) fn grove(&mut self, c: Vec2, z: f32, (r0, r1): (f32, f32), n: usize) {
        for i in 0..n {
            let mut dice = Dice::at(self.world, c + Vec2::new(i as f32, 0.0), 0x4B91);
            let a = (i as f32 + dice.unit()) / n as f32 * TAU * 5.0;
            let p = c + Vec2::from_angle(a) * dice.range(r0, r1);
            let green = dice.pick(&[
                [0.40, 0.62, 0.28],
                [0.30, 0.52, 0.26],
                [0.52, 0.66, 0.30],
                [0.62, 0.36, 0.42],
            ]);
            let tree = dice.unit() < 0.45;
            if tree {
                let up = dice.range(3.6, 7.0);
                let bark = [0.62, 0.48, 0.36];
                self.column(p, z, z + up, (0.3, 0.18), Material::Timber, bark, 9);
                self.crown(p.extend(z + up), dice.range(1.8, 2.9), green);
                let beside = p + Vec2::from_angle(a * 3.0) * 1.3;
                self.crown(beside.extend(z + up * 0.82), dice.range(1.2, 2.0), green);
            } else {
                self.crown(p.extend(z + 0.6), dice.range(0.8, 1.7), green);
            }
        }
    }

    fn crown(&mut self, at: Vec3, size: f32, green: Tint) {
        self.put(
            at,
            Quat::from_rotation_z(at.x),
            Vec3::new(size, size, size * 0.72),
            Shape::Rock,
            Material::FieldStone,
            green,
            8,
        );
    }

    /// The Oathgate on the highest of the terraces, whose garden was cleared away for it.
    fn valhav_gate(&mut self) {
        let (c, z) = (garden(0), garden_z(0));
        let slate = [0.62, 0.72, 0.80];
        let dark = Material::DarkAshlar;
        self.column(c, z - 1.0, z + 0.7, (50.0, 50.0), STONE, ROSE, 6);
        self.column(c, z, z + 1.3, (48.0, 48.0), STONE, PALE, 6);
        self.column(c, z, z + 1.4, (45.0, 45.0), dark, slate, 7);
        self.column(c, z, z + 1.5, (42.0, 42.0), STONE, PALE, 7);
        self.column(c, z, z + 1.6, (19.0, 19.0), dark, slate, 8);
        // The round house in the middle from which it is worked.
        self.column(c, z, z + 8.6, (5.6, 5.4), STONE, ROSE, 6);
        for i in 0..10 {
            let d = Vec2::from_angle(i as f32 / 10.0 * TAU);
            self.column(c + d * 6.6, z + 1.5, z + 8.4, (0.5, 0.42), STONE, PALE, 8);
            self.lamp(c + d * 38.0, 7.0);
        }
        self.column(c, z + 8.4, z + 9.4, (7.4, 7.4), STONE, PALE, 6);
        self.bulb(c, z + 9.4, 6.2, 8.0, Material::Bronze, BRONZE, 6);
        // What is left of the garden, on the edge.
        for i in 0..12 {
            let a = (i as f32 + 0.5) / 12.0 * TAU + side(0).to_angle();
            self.grove(c + Vec2::from_angle(a) * 62.0, z, (0.0, 5.0), 3);
        }
    }

    /// A broad round tower in each corner of the wall.
    fn bastions(&mut self) {
        for i in 0..6 {
            let c = bastion(i);
            let z = self.z(c);
            let tint = self.city.plan.style.wall_tint;
            let m = Material::CremStone;
            self.column(c, z - 3.0, z + 19.0, (27.0, 25.0), m, tint, 4);
            self.column(c, z + 19.0, z + 20.4, (26.6, 26.6), STONE, PALE, 6);
            for k in 0..20 {
                let a = (k as f32 + 0.5) / 20.0 * TAU;
                let edge = Lot {
                    c: c + Vec2::from_angle(a) * 25.4,
                    half: Vec2::new(4.1, 1.0),
                    yaw: a + FRAC_PI_2,
                };
                self.block(edge, z + 20.3, z + 22.4, Shape::Battlement, m, tint, 8);
            }
            self.column(c, z + 20.0, z + 32.0, (12.0, 11.2), STONE, ROSE, 5);
            self.column(c, z + 32.0, z + 33.0, (12.6, 12.6), STONE, PALE, 7);
            let lid = Lot {
                c,
                half: Vec2::splat(11.6),
                yaw: 0.0,
            };
            let (z0, z1) = (z + 33.0, z + 42.0);
            self.block(lid, z0, z1, Shape::Cupola, Material::Bronze, VERDIGRIS, 5);
            let banner = self.city.plan.style.banner;
            for k in 0..6 {
                let a = (k as f32 + 0.5) * FRAC_PI_3;
                let cloth = Lot {
                    c: c + Vec2::from_angle(a) * 26.2,
                    half: Vec2::new(1.7, 0.1),
                    yaw: a + FRAC_PI_2,
                };
                let m = Material::Canvas;
                self.block(cloth, z + 7.0, z + 17.0, Shape::Box, m, banner, 8);
            }
        }
    }

    /// The quay under the cliffs, with sheds, cranes and lights.
    fn docks(&mut self) {
        let edge = HEART.y - QUAY_M;
        let grey = [0.78, 0.74, 0.70];
        let dark = Material::DarkAshlar;
        const PIECE_M: f32 = 11.0;
        let n = (QUAY_HALF_M / PIECE_M) as i32;
        for i in -n..n {
            let x = (i as f32 + 0.5) * PIECE_M;
            let wall = Lot {
                c: Vec2::new(x, edge - 2.6),
                half: Vec2::new(PIECE_M * 0.5, 3.2),
                yaw: 0.0,
            };
            self.block(wall, -10.0, QUAY_Z + 0.15, Shape::Box, dark, grey, 6);
        }
        for i in 0..10 {
            let x = (i as f32 - 4.5) * 62.0;
            let mut dice = Dice::at(self.world, Vec2::new(x, edge), 0x4B92);
            self.crane(Vec2::new(x + 9.0, edge + 4.0), Vec2::NEG_Y);
            if x.abs() < 40.0 {
                continue;
            }
            let shed = Lot {
                c: Vec2::new(x, edge + 25.0),
                half: Vec2::new(dice.range(17.0, 26.0), 7.6),
                yaw: 0.0,
            };
            let up = QUAY_Z + dice.range(6.5, 9.0);
            let wall = dice.pick(&[ROSE, grey, PALE]);
            self.block(
                shed,
                QUAY_Z - 1.0,
                up,
                Shape::Box,
                Material::Facade,
                wall,
                6,
            );
            let roof = Lot {
                half: shed.half + 0.6,
                ..shed
            };
            let slate = Material::StormRoof;
            self.block(roof, up, up + 6.0, Shape::GableRoof, slate, PLUM, 6);
        }
        for flank in [-1.0f32, 1.0] {
            let root = Vec2::new(flank * (QUAY_HALF_M - 8.0), edge);
            let end = Vec2::new(flank * (QUAY_HALF_M - 50.0), edge - 230.0);
            let (a, b) = (root.extend(QUAY_Z + 0.2), end.extend(QUAY_Z + 0.2));
            self.sloped(a, b, 5.0, 14.0, Shape::Box, dark, grey, 5);
            self.column(end, -11.0, QUAY_Z + 1.0, (14.0, 11.0), dark, grey, 5);
            self.column(end, QUAY_Z, 31.0, (4.6, 3.2), STONE, ROSE, 4);
            self.column(end, 31.0, 32.0, (4.6, 4.6), STONE, PALE, 6);
            let light = [1.0, 0.78, 0.44];
            let glass = Material::StormlightGlass;
            self.column(end, 32.0, 35.4, (2.0, 2.0), glass, light, 5);
            self.column(end, 35.4, 36.0, (3.9, 3.9), STONE, PALE, 6);
            self.bulb(end, 36.0, 3.6, 5.6, Material::Bronze, VERDIGRIS, 5);
        }
    }
}
