//! One of the monasteries of Shinovar, on its hill of bare rock. From the books: they are of stone, where nothing else
//! in the country is, soldiers and shamans live in them, and each keeps something that is not shown to visitors. How
//! this one looks is ours: a great tower of blocks, four ranges around a cloister, a round hall with ten pillars, and
//! at the foot of the hill the wooden houses of the people who bring food up.

use super::*;
use crate::monastery_ground::{self as hill, WAYS};

const STONE: Material = Material::PaleLimestone;
const GREY: [f32; 3] = [0.80, 0.79, 0.76];
const DARK: [f32; 3] = [0.62, 0.62, 0.62];
const SLATE: [f32; 3] = [0.52, 0.55, 0.60];
const WINDOW: [f32; 3] = [0.10, 0.11, 0.13];
const COURT: Vec2 = Vec2::new(-14.0, 14.0);
const COURT_HALF: Vec2 = Vec2::new(17.0, 14.0);

impl Builder<'_> {
    pub(super) fn shin_monastery(&mut self) {
        self.cloister();
        self.great_tower(COURT + Vec2::new(-26.0, 22.0));
        let hall = Vec2::new(44.0, 26.0);
        self.round_hall(hall);
        // Dormitories and stores with their backs to the wall.
        for (at, long, yaw) in [
            (Vec2::new(-65.0, -8.0), 15.0, FRAC_PI_2 + 0.10),
            (Vec2::new(-51.0, -44.0), 14.0, -0.86),
            (Vec2::new(-14.0, -65.0), 13.0, -0.20),
            (Vec2::new(60.0, -22.0), 16.0, FRAC_PI_2 + 0.28),
            (Vec2::new(36.0, 60.0), 11.0, -0.55),
        ] {
            let lot = Lot {
                c: at,
                half: Vec2::new(long, 5.2),
                yaw,
            };
            self.range(lot, 2, GREY);
        }
        self.training_yard(Vec2::new(-14.0, -34.0));
        self.well(Vec2::new(30.0, -8.0));
        for way in WAYS {
            for r in [22.0, 44.0, 66.0] {
                let side = way.perp() * 5.4;
                for s in [-1.0f32, 1.0] {
                    let p = way * r + side * s;
                    if p.distance(COURT) > 40.0 {
                        self.lamp(p, 3.4);
                    }
                }
            }
        }
        self.farmers();
    }

    /// Ten pillars around a drum without windows, under a cone of slate.
    fn round_hall(&mut self, c: Vec2) {
        let z = self.z(c);
        for (k, r) in [14.6f32, 13.9, 13.2].into_iter().enumerate() {
            let top = z + 0.3 + k as f32 * 0.3;
            self.column(c, z - 1.0, top, (r, r), STONE, DARK, 7);
        }
        self.column(c, z, z + 9.6, (8.8, 8.6), STONE, GREY, 5);
        for k in 0..10 {
            let p = c + Vec2::from_angle((k as f32 + 0.5) / 10.0 * TAU) * 11.7;
            self.column(p, z + 0.8, z + 8.2, (0.95, 0.75), STONE, GREY, 7);
            self.column(p, z + 0.8, z + 1.5, (1.3, 1.2), STONE, DARK, 9);
            self.column(p, z + 7.6, z + 8.3, (0.9, 1.3), STONE, DARK, 9);
        }
        self.column(c, z + 8.2, z + 9.2, (12.9, 12.9), STONE, GREY, 6);
        let roof = Material::StormRoof;
        self.column(c, z + 9.2, z + 13.4, (13.4, 7.4), roof, SLATE, 5);
        self.column(c, z + 13.2, z + 15.2, (6.6, 6.4), STONE, GREY, 6);
        self.column(c, z + 15.2, z + 19.4, (7.3, 0.4), roof, SLATE, 5);
        let door = Lot {
            c: c - Vec2::X * 8.8,
            half: Vec2::new(0.15, 1.3),
            yaw: 0.0,
        };
        self.block(
            door,
            z + 0.9,
            z + 4.6,
            Shape::Box,
            Material::Timber,
            [0.4, 0.3, 0.24],
            9,
        );
    }

    /// A long house of two or three floors under a steep roof of slate.
    fn range(&mut self, lot: Lot, floors: u32, tint: [f32; 3]) {
        let (lo, hi) = self.span(&lot);
        let eaves = hi + 0.3 + floors as f32 * STOREY_M;
        self.block(lot, lo - 1.0, eaves, Shape::Box, Material::Facade, tint, 6);
        let foot = Lot {
            half: lot.half + 0.35,
            ..lot
        };
        self.block(foot, lo - 1.2, hi + 0.7, Shape::Box, STONE, DARK, 8);
        let over = Lot {
            half: lot.half + 0.6,
            ..lot
        };
        let roof = Material::StormRoof;
        let high = lot.half.y * 1.25;
        self.block(
            over,
            eaves - 0.1,
            eaves + high,
            Shape::HipRoof,
            roof,
            SLATE,
            6,
        );
        let n = (lot.half.x / 5.0).round().max(1.0) as i32;
        for i in -n..=n {
            for side in [-1.0f32, 1.0] {
                let q = Vec2::new(i as f32 / n as f32 * (lot.half.x - 0.8), side * lot.half.y);
                let prop = Lot {
                    c: lot.c + Vec2::from_angle(lot.yaw).rotate(q),
                    half: Vec2::new(0.45, 0.8),
                    yaw: lot.yaw,
                };
                self.block(prop, lo - 1.0, eaves - 1.4, Shape::Box, STONE, DARK, 9);
            }
        }
        for x in [-0.55f32, 0.5] {
            let at = Vec2::from_angle(lot.yaw) * lot.half.x * x;
            let flue = Lot {
                c: lot.c + at,
                half: Vec2::new(0.8, 0.6),
                yaw: lot.yaw,
            };
            self.block(flue, eaves, eaves + high + 1.3, Shape::Box, STONE, DARK, 8);
        }
    }

    fn cloister(&mut self) {
        let (hx, hy) = (COURT_HALF.x, COURT_HALF.y);
        let deep = 5.0;
        for (at, long, yaw, floors) in [
            (
                Vec2::new(0.0, hy + 3.0 + deep),
                hx + 3.0 + deep * 2.0,
                0.0,
                3,
            ),
            (
                Vec2::new(0.0, -hy - 3.0 - deep),
                hx + 3.0 + deep * 2.0,
                0.0,
                2,
            ),
            (Vec2::new(-hx - 3.0 - deep, 0.0), hy + 3.0, FRAC_PI_2, 2),
            (Vec2::new(hx + 3.0 + deep, 0.0), hy + 3.0, FRAC_PI_2, 2),
        ] {
            let lot = Lot {
                c: COURT + at,
                half: Vec2::new(long, deep),
                yaw,
            };
            self.range(lot, floors, GREY);
        }
        // The covered walk around the garden: arches on slim pillars under a sloping roof.
        let z = self.z(COURT);
        for (n, out, reach, along) in [
            (Vec2::Y, hy, hx, 7),
            (-Vec2::Y, hy, hx, 7),
            (Vec2::X, hx, hy, 6),
            (-Vec2::X, hx, hy, 6),
        ] {
            let x = n.perp();
            let bay = reach * 2.0 / along as f32;
            for i in 0..along {
                let c = COURT + n * out + x * (-reach + bay * (i as f32 + 0.5));
                let arch = Lot {
                    c,
                    half: Vec2::new(bay * 0.5, 0.35),
                    yaw: x.to_angle(),
                };
                self.block(arch, z + 1.9, z + 3.9, Shape::Arch, STONE, GREY, 8);
                let p = c - x * bay * 0.5;
                self.column(p, z - 0.3, z + 2.1, (0.30, 0.26), STONE, GREY, 9);
            }
            let roof = Lot {
                c: COURT + n * (out + 1.4),
                half: Vec2::new(reach + 3.0, 1.9),
                yaw: x.to_angle(),
            };
            self.block(
                roof,
                z + 3.8,
                z + 4.2,
                Shape::Box,
                Material::StormRoof,
                SLATE,
                8,
            );
        }
        // One tree, in a round bed of earth.
        self.column(COURT, z - 0.2, z + 0.55, (5.2, 5.0), STONE, DARK, 8);
        self.column(
            COURT,
            z,
            z + 0.62,
            (4.6, 4.6),
            Material::Crop,
            [0.5, 0.62, 0.3],
            8,
        );
        let bark = [0.60, 0.48, 0.38];
        self.column(COURT, z, z + 5.0, (0.55, 0.35), Material::Timber, bark, 8);
        let mut dice = Dice(0x5B10);
        for k in 0..7 {
            let a = k as f32 / 7.0 * TAU;
            let r = if k == 0 { 0.0 } else { 2.4 };
            let p = COURT + Vec2::from_angle(a) * r;
            let half = Vec3::new(2.7, 2.4, 1.9) * dice.range(0.8, 1.15);
            let at = p.extend(z + 6.2 + dice.range(-0.5, 1.1));
            let green = [0.36, 0.58, 0.22];
            let turn = Quat::from_rotation_z(a);
            self.put(at, turn, half, Shape::Rock, Material::Crop, green, 8);
        }
    }

    /// Four storeys of great blocks, each a little narrower, with ribs at the corners and slits for windows.
    fn great_tower(&mut self, c: Vec2) {
        let z = self.z(c);
        let stages = [
            (9.0, 0.0, 17.0),
            (8.3, 17.0, 32.0),
            (7.6, 32.0, 45.0),
            (6.9, 45.0, 55.0),
        ];
        let square = |half: f32| Lot {
            c,
            half: Vec2::splat(half),
            yaw: 0.0,
        };
        for (i, (half, lo, hi)) in stages.into_iter().enumerate() {
            let tint = GREY.map(|v| v * (0.90 + 0.05 * i as f32));
            let from = if i == 0 { z - 2.0 } else { z + lo };
            self.block(square(half), from, z + hi, Shape::Box, STONE, tint, 4);
            self.block(
                square(half + 0.5),
                z + hi - 0.9,
                z + hi,
                Shape::Box,
                STONE,
                DARK,
                7,
            );
            for sx in [-1.0f32, 1.0] {
                for sy in [-1.0f32, 1.0] {
                    let rib = Lot {
                        c: c + Vec2::new(sx, sy) * (half - 0.4),
                        half: Vec2::splat(1.5),
                        yaw: 0.0,
                    };
                    self.block(rib, from, z + hi - 1.0, Shape::Box, STONE, tint, 6);
                }
            }
            for side in 0..4 {
                let out = Vec2::from_angle(side as f32 * FRAC_PI_2);
                for k in [-1.0f32, 0.0, 1.0] {
                    let slit = Lot {
                        c: c + out * half + out.perp() * k * half * 0.45,
                        half: Vec2::new(0.12, 0.38),
                        yaw: out.to_angle(),
                    };
                    let (a, b) = (z + lo + (hi - lo) * 0.32, z + lo + (hi - lo) * 0.74);
                    self.block(slit, a, b, Shape::Box, Material::DarkAshlar, WINDOW, 9);
                }
            }
        }
        let top = z + 55.0;
        for side in 0..4 {
            let out = Vec2::from_angle(side as f32 * FRAC_PI_2);
            for k in -2..=2 {
                let tooth = Lot {
                    c: c + out * 6.7 + out.perp() * k as f32 * 3.1,
                    half: Vec2::new(0.6, 0.95),
                    yaw: out.to_angle(),
                };
                self.block(tooth, top, top + 1.9, Shape::Box, STONE, GREY, 8);
            }
        }
        let roof = Material::StormRoof;
        self.block(square(5.4), top, top + 9.5, Shape::HipRoof, roof, SLATE, 5);
        self.column(
            c,
            top + 8.6,
            top + 13.5,
            (0.22, 0.08),
            Material::Bronze,
            [0.8, 0.66, 0.4],
            8,
        );
        // Its door, above a stair.
        for i in 0..7 {
            let tread = Lot {
                c: c + Vec2::new(0.0, -9.6 - i as f32 * 0.55),
                half: Vec2::new(2.2, 0.55),
                yaw: 0.0,
            };
            self.block(
                tread,
                z - 1.0,
                z + 2.0 - i as f32 * 0.29,
                Shape::Box,
                STONE,
                DARK,
                9,
            );
        }
        let door = Lot {
            c: c + Vec2::new(0.0, -9.05),
            half: Vec2::new(1.2, 0.12),
            yaw: 0.0,
        };
        self.block(
            door,
            z + 2.0,
            z + 5.2,
            Shape::Box,
            Material::Timber,
            [0.4, 0.3, 0.24],
            9,
        );
    }

    /// Posts to strike at, racks with staves, and benches along the side.
    fn training_yard(&mut self, c: Vec2) {
        let wood = [0.72, 0.62, 0.48];
        for i in -3..=3i32 {
            for j in 0..2 {
                let p = c + Vec2::new(i as f32 * 5.0, j as f32 * 7.0 - 3.5);
                let z = self.z(p);
                self.column(p, z - 0.3, z + 1.9, (0.17, 0.14), Material::Timber, wood, 9);
                let arm = Lot {
                    c: p,
                    half: Vec2::new(0.75, 0.07),
                    yaw: 0.4 * i as f32,
                };
                self.block(
                    arm,
                    z + 1.35,
                    z + 1.5,
                    Shape::Box,
                    Material::Timber,
                    wood,
                    10,
                );
            }
        }
        for s in [-1.0f32, 1.0] {
            let bench = Lot {
                c: c + Vec2::new(s * 21.0, 0.0),
                half: Vec2::new(0.3, 5.0),
                yaw: 0.0,
            };
            let z = self.z(bench.c);
            self.block(bench, z, z + 0.5, Shape::Box, STONE, DARK, 9);
        }
    }

    fn well(&mut self, p: Vec2) {
        let z = self.z(p);
        self.column(p, z - 0.5, z + 0.9, (1.7, 1.6), STONE, DARK, 8);
        self.column(
            p,
            z,
            z + 0.94,
            (1.2, 1.2),
            Material::Bronze,
            [0.10, 0.40, 1.2],
            9,
        );
        for s in [-1.0f32, 1.0] {
            let post = p + Vec2::X * s * 1.5;
            self.column(
                post,
                z,
                z + 2.8,
                (0.13, 0.12),
                Material::Timber,
                [0.6; 3],
                9,
            );
        }
        let roof = Lot {
            c: p,
            half: Vec2::new(2.2, 1.7),
            yaw: 0.0,
        };
        self.block(
            roof,
            z + 2.7,
            z + 4.1,
            Shape::GableRoof,
            Material::StormRoof,
            SLATE,
            8,
        );
    }

    /// Those who do not walk on stone live below: houses of wood and clay along both roads, with their fields.
    fn farmers(&mut self) {
        let roofs = [[0.86, 0.72, 0.46], [0.78, 0.66, 0.44], [0.92, 0.80, 0.54]];
        let walls = [[1.0, 0.95, 0.84], [0.94, 0.86, 0.72], [0.98, 0.90, 0.80]];
        for (k, d) in WAYS.into_iter().enumerate() {
            for i in 0..5 {
                for side in [-1.0f32, 1.0] {
                    let mut dice = Dice(hash2(0x5B20 + k as u64, i, side as i64));
                    if dice.unit() < 0.15 {
                        continue;
                    }
                    let r = hill::FOOT_M + 28.0 + i as f32 * 25.0 + dice.range(-3.0, 3.0);
                    let c = d * r + d.perp() * side * dice.range(17.0, 22.0);
                    let lot = Lot {
                        c,
                        half: Vec2::new(dice.range(5.0, 7.0), dice.range(3.6, 4.4)),
                        yaw: d.to_angle() + dice.range(-0.08, 0.08),
                    };
                    self.yard_around(&lot);
                    let (lo, hi) = self.span(&lot);
                    let eaves = hi + 2.9;
                    let wall = dice.pick(&walls);
                    self.block(lot, lo - 0.6, eaves, Shape::Box, Material::Facade, wall, 8);
                    let over = Lot {
                        half: lot.half + 0.7,
                        ..lot
                    };
                    let thatch = dice.pick(&roofs);
                    let skin = Material::StormRoof;
                    let ridge = eaves + lot.half.y * 1.2;
                    self.block(over, eaves - 0.3, ridge, Shape::GableRoof, skin, thatch, 8);
                }
            }
        }
    }
}
