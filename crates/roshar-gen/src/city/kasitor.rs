//! Kasitor: the quay with the stands from which people watch the bay, the four golden pedestals in the water,
//! the tower that tells the hour, the golden hall over the city, and lights on both horns.

use super::parts::{BRONZE, Tint};
use super::*;
use crate::kasitor_ground::*;

const GOLD: Tint = [1.16, 0.90, 0.40];
const BRICK: Tint = [0.86, 0.52, 0.34];
const CREAM: Tint = [0.98, 0.88, 0.68];
const GREY: Tint = [0.80, 0.75, 0.68];
const STONE: Material = Material::PaleLimestone;
const METAL: Material = Material::Bronze;
/// Where the pedestals stand, from the quay.
const VISITOR_M: f32 = -150.0;

/// A rectangle around the bay: `half.x` along the quay, its front towards the water.
fn lot(a: f32, d: f32, half: Vec2) -> Lot {
    let out = way(a);
    Lot {
        c: at(a, d),
        half,
        yaw: out.to_angle() - FRAC_PI_2,
    }
}

impl Builder<'_> {
    pub(super) fn kasitor(&mut self) {
        self.kasitor_quay();
        self.pedestals();
        for k in [-3, -2, -1, 1, 2, 3] {
            self.stand(k as f32 * 0.098);
        }
        self.golden_hall();
        self.tower_of_the_hour();
        for side in [-1.0f32, 1.0] {
            self.horn(side);
        }
        for a in AVENUES {
            self.ramp_walls(a);
            for d in (52..590).step_by(30) {
                if a == 0.0 && d > 400 {
                    break;
                }
                for flank in [-1.0f32, 1.0] {
                    let p = at(a, d as f32) + way(a).perp() * flank * (AVENUE_HALF_M - 0.8);
                    self.lamp(p, 4.0);
                }
            }
        }
    }

    /// Low walls beside an avenue where it passes through the edge of a tier and the ground beside it is higher
    /// or lower.
    fn ramp_walls(&mut self, a: f32) {
        const PIECE_M: f32 = 6.0;
        let m = Material::CremStone;
        let tint = self.city.plan.style.wall_tint;
        for (brink, _) in BRINKS {
            for flank in [-1.0f32, 1.0] {
                let beside = |d: f32, by: f32| at(a, d) + way(a).perp() * flank * by;
                let edge = |d: f32| {
                    let (road, ground) = (
                        self.z(beside(d, AVENUE_HALF_M - 0.5)),
                        self.z(beside(d, AVENUE_HALF_M + 2.2)),
                    );
                    (road.min(ground), road.max(ground))
                };
                let pieces: Vec<_> = (-6..6)
                    .map(|k| {
                        let d = brink + 1.5 + k as f32 * PIECE_M;
                        (d, edge(d), edge(d + PIECE_M))
                    })
                    .filter(|(_, p, q)| (p.1 - p.0).max(q.1 - q.0) > 0.45)
                    .collect();
                for (d, p, q) in pieces {
                    let top = |d: f32, z: f32| beside(d, AVENUE_HALF_M + 0.9).extend(z + 0.9);
                    let (from, to) = (top(d, p.1), top(d + PIECE_M, q.1));
                    let depth = p.1.max(q.1) - p.0.min(q.0) + 2.2;
                    self.sloped(from, to, 0.45, depth, Shape::Box, m, tint, 8);
                }
            }
        }
    }

    fn kasitor_quay(&mut self) {
        const PIECE_M: f32 = 11.0;
        let dark = Material::DarkAshlar;
        let n = (END * QUAY_M / PIECE_M) as i32;
        let step = END / n as f32;
        for i in -n..n {
            let a = (i as f32 + 0.5) * step;
            let wall = lot(a, -1.4, Vec2::new(PIECE_M * 0.51, 2.6));
            self.block(wall, -9.0, QUAY_Z + 0.15, Shape::Box, dark, GREY, 6);
            let curb = lot(a, -3.4, Vec2::new(PIECE_M * 0.505, 0.45));
            self.block(curb, QUAY_Z, QUAY_Z + 0.4, Shape::Box, STONE, CREAM, 9);
            if i % 3 == 0 {
                self.lamp(at(a, 5.0), 4.2);
            }
        }
        // In front of the middle a round deck reaches out over the water.
        let (from, to) = (at(0.0, 2.0), at(0.0, -52.0));
        self.sloped(
            from.extend(QUAY_Z + 0.2),
            to.extend(QUAY_Z + 0.2),
            5.0,
            1.4,
            Shape::Box,
            STONE,
            CREAM,
            5,
        );
        for k in 0..4 {
            let p = at(0.0, -8.0 - 12.0 * k as f32);
            self.column(p, -13.0, QUAY_Z - 1.0, (3.6, 3.0), dark, GREY, 7);
        }
        self.column(to, -14.0, QUAY_Z - 0.8, (13.0, 12.0), dark, GREY, 5);
        self.column(
            to,
            QUAY_Z - 0.8,
            QUAY_Z + 0.25,
            (17.0, 17.0),
            STONE,
            CREAM,
            5,
        );
        const RAILS: usize = 22;
        for i in 0..RAILS {
            let a = i as f32 / RAILS as f32 * TAU;
            let d = Vec2::from_angle(a);
            if d.dot(way(0.0)) > 0.92 {
                continue;
            }
            let rail = Lot {
                c: to + d * 16.6,
                half: Vec2::new(16.6 * TAU * 0.5 / RAILS as f32, 0.2),
                yaw: a + FRAC_PI_2,
            };
            let z = QUAY_Z + 0.2;
            self.block(rail, z, z + 1.15, Shape::Balustrade, STONE, CREAM, 8);
        }
    }

    /// Four of them, around the place where the great spren of the bay rises in the morning.
    fn pedestals(&mut self) {
        for (x, y) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let out = way(0.0);
            let p = at(0.0, VISITOR_M) + (out * y + out.perp() * x) * 21.0;
            self.column(p, -14.0, 1.4, (6.6, 5.4), Material::DarkAshlar, GREY, 4);
            self.column(p, 1.4, 2.6, (5.0, 4.6), METAL, GOLD, 4);
            self.column(p, 2.6, 9.0, (3.5, 2.8), METAL, GOLD, 3);
            self.column(p, 9.0, 10.4, (2.9, 4.8), METAL, GOLD, 4);
            self.column(p, 10.4, 11.2, (5.0, 5.0), METAL, GOLD, 3);
        }
    }

    /// Benches in rising rows, under cloth.
    fn stand(&mut self, a: f32) {
        const ROWS: usize = 6;
        let wood = Material::Timber;
        for row in 0..ROWS {
            let up = QUAY_Z + 0.45 + 0.5 * row as f32;
            let bench = lot(a, 14.0 + 1.25 * row as f32, Vec2::new(17.0, 0.625));
            let tint = [0.86, 0.72, 0.54].map(|c| c * (0.94 + 0.03 * (row % 3) as f32));
            self.block(bench, QUAY_Z - 0.4, up, Shape::Box, wood, tint, 7);
        }
        let back = QUAY_Z + 0.45 + 0.5 * ROWS as f32;
        for side in [-1.0f32, 1.0] {
            let wall = Lot {
                c: at(a, 17.2) + way(a).perp() * side * 17.3,
                half: Vec2::new(0.35, 4.0),
                yaw: way(a).to_angle() - FRAC_PI_2,
            };
            self.block(wall, QUAY_Z - 0.4, back, Shape::Box, STONE, CREAM, 7);
        }
        for k in 0..5 {
            let x = (k as f32 - 2.0) * 8.4;
            for (d, high) in [(16.4, 5.4), (21.4, 6.6)] {
                let p = at(a, d) + way(a).perp() * x;
                self.column(
                    p,
                    QUAY_Z - 0.4,
                    QUAY_Z + high,
                    (0.16, 0.12),
                    wood,
                    [0.6; 3],
                    10,
                );
            }
        }
        let cloth = [GOLD.map(|c| c * 0.86), [0.96, 0.92, 0.82]];
        for k in 0..4 {
            let x = (k as f32 - 1.5) * 8.4;
            let on = |d: f32, z: f32| (at(a, d) + way(a).perp() * x).extend(z);
            let (front, rear) = (on(15.4, QUAY_Z + 5.3), on(22.0, QUAY_Z + 6.8));
            let dye = cloth[k % 2];
            self.sloped(front, rear, 4.2, 0.08, Shape::Box, Material::Canvas, dye, 7);
        }
    }

    fn golden_hall(&mut self) {
        let (a, mid) = (0.0, 500.0);
        let part = |x: f32, d: f32, hx: f32, hy: f32| {
            let mut l = lot(a, d, Vec2::new(hx, hy));
            l.c += way(a).perp() * x;
            l
        };
        let whole = part(0.0, mid, 74.0, 42.0);
        let (lo, hi) = self.span(&whole);
        let floor = hi + 1.6;
        self.block(whole, lo - 2.0, floor, Shape::Box, STONE, CREAM, 5);
        // Steps along the front.
        for k in 0..12 {
            let d = mid - 42.0 - 0.45 - 0.9 * k as f32;
            let z = floor - 0.28 * (k + 1) as f32;
            self.block(
                part(0.0, d, 24.0, 0.47),
                lo - 2.0,
                z,
                Shape::Box,
                STONE,
                CREAM,
                8,
            );
        }
        let front = Material::Facade;
        let box_ = Shape::Box;
        // The hall between two long wings.
        for side in [-1.0f32, 1.0] {
            let wing = part(side * 48.0, mid + 4.0, 20.0, 26.0);
            self.block(wing, floor, floor + 16.5, box_, front, BRICK, 4);
            let cornice = Lot {
                half: wing.half + 0.8,
                ..wing
            };
            self.block(cornice, floor + 16.5, floor + 17.6, box_, STONE, CREAM, 6);
            let roof = Lot {
                half: wing.half + 0.4,
                ..wing
            };
            let tiles = [1.22, 0.84, 0.34];
            self.block(
                roof,
                floor + 17.6,
                floor + 26.0,
                Shape::HipRoof,
                Material::StormRoof,
                tiles,
                5,
            );
            for y in [-1.0f32, 1.0] {
                let p = part(side * 69.0, mid + 4.0 + y * 27.0, 0.0, 0.0).c;
                self.column(p, floor - 1.0, floor + 21.0, (4.4, 4.0), STONE, CREAM, 5);
                self.bulb(p, floor + 21.0, 4.3, 7.4, METAL, GOLD, 5);
            }
        }
        let hall = part(0.0, mid + 2.0, 28.5, 30.0);
        self.block(hall, floor, floor + 23.0, box_, STONE, CREAM, 4);
        let cornice = Lot {
            half: hall.half + 1.0,
            ..hall
        };
        self.block(
            cornice,
            floor + 23.0,
            floor + 24.6,
            box_,
            STONE,
            GOLD.map(|c| c * 0.8),
            5,
        );
        let (left, right) = (
            part(-25.0, mid - 36.0, 0.0, 0.0).c,
            part(25.0, mid - 36.0, 0.0, 0.0).c,
        );
        self.colonnade(left, right, floor, floor + 17.0, 1.25, CREAM);
        let porch = part(0.0, mid - 33.0, 28.0, 5.2);
        self.block(porch, floor + 19.4, floor + 21.0, box_, STONE, CREAM, 5);
        let doors = part(0.0, mid - 28.2, 4.0, 0.3);
        self.block(doors, floor, floor + 9.0, box_, METAL, BRONZE, 7);
        let (c, up) = (hall.c, floor + 24.6);
        self.arcade(c, 22.0, (up, up + 8.5), 24, 1.0, CREAM, 5, |_| false);
        self.column(c, up, up + 8.5, (18.6, 18.6), STONE, BRICK, 5);
        self.column(c, up + 8.5, up + 9.8, (23.6, 23.6), STONE, CREAM, 5);
        let dome = Lot {
            c,
            half: Vec2::splat(22.0),
            yaw: 0.0,
        };
        let top = up + 9.8 + 20.0;
        self.block(dome, up + 9.8, top, Shape::Cupola, METAL, GOLD, 3);
        self.column(c, top - 0.5, top + 8.0, (1.1, 0.1), METAL, GOLD, 5);
    }

    /// Four-sided, of brick, with an open floor for the gongs below its top.
    fn tower_of_the_hour(&mut self) {
        let base = lot(0.0, 272.0, Vec2::splat(6.4));
        let (lo, hi) = self.span(&base);
        let ring = |by: f32| Lot {
            half: base.half + by,
            ..base
        };
        self.block(ring(3.0), lo - 1.0, hi + 0.8, Shape::Box, STONE, CREAM, 7);
        self.block(ring(1.8), lo - 1.0, hi + 1.4, Shape::Box, STONE, CREAM, 8);
        let z = hi + 1.4;
        self.block(
            base,
            z,
            z + 36.0,
            Shape::Box,
            Material::OchrePlaster,
            BRICK,
            4,
        );
        for k in 1..4 {
            let at = z + 9.0 * k as f32;
            self.block(
                ring(0.35),
                at - 0.35,
                at + 0.35,
                Shape::Box,
                STONE,
                CREAM,
                7,
            );
        }
        self.block(ring(1.0), z + 36.0, z + 37.2, Shape::Box, STONE, CREAM, 5);
        for (x, y) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = base.c + Vec2::from_angle(base.yaw).rotate(Vec2::new(x, y) * 5.2);
            self.column(p, z + 37.2, z + 44.0, (0.9, 0.8), STONE, CREAM, 6);
        }
        self.column(base.c, z + 38.6, z + 42.4, (1.9, 1.3), METAL, BRONZE, 7);
        self.block(ring(0.6), z + 44.0, z + 45.2, Shape::Box, STONE, CREAM, 5);
        self.bulb(base.c, z + 45.2, 5.6, 10.0, METAL, GOLD, 4);
        // A golden disc on the side of the bay, for the shadow of its rod.
        let face = base.c - way(0.0) * 6.5;
        let turn = Quat::from_rotation_z(base.yaw) * Quat::from_rotation_x(FRAC_PI_2);
        let disc = Vec3::new(3.6, 3.6, 0.18);
        self.put(
            face.extend(z + 31.0),
            turn,
            disc,
            Shape::Cylinder,
            METAL,
            GOLD,
            6,
        );
        let tip = face - way(0.0) * 2.6;
        self.sloped(
            face.extend(z + 31.6),
            tip.extend(z + 31.0),
            0.1,
            0.2,
            Shape::Box,
            METAL,
            BRONZE,
            9,
        );
    }

    /// Warehouses and cranes along a horn, a round fort where the wall meets it, and a light at its end.
    fn horn(&mut self, side: f32) {
        for k in 0..9 {
            let a = side * (1.56 + 0.066 * k as f32);
            let wide = 11.8;
            let deep = ((depth(a) - 40.0) * 0.5).min(13.0);
            let mut dice = Dice::at(self.world, at(a, 30.0), 0x4B93);
            let shed = lot(a, 24.0 + deep, Vec2::new(wide, deep));
            let (lo, _) = self.span(&shed);
            let up = QUAY_Z + dice.range(6.5, 9.5);
            let wall = dice.pick(&[BRICK, CREAM, [0.92, 0.70, 0.42]]);
            self.block(shed, lo - 1.0, up, Shape::Box, Material::Facade, wall, 6);
            let roof = Lot {
                half: shed.half + 0.6,
                ..shed
            };
            let tiles = [0.98, 0.62, 0.40];
            self.block(
                roof,
                up,
                up + 6.0,
                Shape::GableRoof,
                Material::StormRoof,
                tiles,
                6,
            );
            if k % 2 == 0 {
                self.crane(at(a + side * 0.033, 5.0), -way(a));
            }
        }
        let fort = at(side * 1.42, depth(1.42) - 14.0);
        self.tower(
            fort,
            self.z(fort) - 6.0,
            QUAY_Z + 19.0,
            12.0,
            [0.82, 0.62, 0.46],
        );

        let end = at(side * (END - 0.004), TIP_M);
        let base = self.z(end);
        self.column(
            end,
            base - 6.0,
            base + 2.0,
            (17.0, 15.0),
            Material::DarkAshlar,
            GREY,
            5,
        );
        self.column(end, base + 2.0, base + 34.0, (6.4, 4.2), STONE, CREAM, 3);
        self.column(end, base + 34.0, base + 35.2, (6.0, 6.0), STONE, BRICK, 5);
        let light = [1.0, 0.78, 0.44];
        self.column(
            end,
            base + 35.2,
            base + 39.2,
            (2.6, 2.6),
            Material::StormlightGlass,
            light,
            4,
        );
        for k in 0..6 {
            let p = end + Vec2::from_angle(k as f32 / 6.0 * TAU) * 4.4;
            self.column(p, base + 35.2, base + 39.2, (0.4, 0.4), STONE, CREAM, 8);
        }
        self.column(end, base + 39.2, base + 40.0, (5.2, 5.2), STONE, CREAM, 5);
        self.bulb(end, base + 40.0, 4.8, 7.6, METAL, GOLD, 4);
    }
}
