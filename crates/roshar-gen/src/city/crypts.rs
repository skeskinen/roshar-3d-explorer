//! The Shallow Crypts: vaulted houses along the sunken lanes, their fronts in the rock; inns and stores behind the
//! quay, the yard where slaves are sold, the harbourmaster's tower and the mole with its light.

use super::parts::Tint;
use super::yeddaw::{Course, Taken};
use super::*;
use crate::crypts_ground::*;

const SLATE: Tint = [0.62, 0.66, 0.72];
const GREY: Tint = [0.80, 0.80, 0.78];
const TAR: Tint = [0.52, 0.45, 0.38];
const ROCK: Material = Material::DarkAshlar;
const CREM: Material = Material::CremStone;
const WOOD: Material = Material::Timber;
/// From the front of a house to its back.
const HOUSE_M: f32 = 11.6;

fn upright(c: Vec2, hx: f32, hy: f32) -> Lot {
    Lot {
        c,
        half: Vec2::new(hx, hy),
        yaw: 0.0,
    }
}

impl Builder<'_> {
    pub(super) fn crypts(&mut self) {
        let mut taken = Taken::default();
        let (yard, half) = YARD;
        let corner = |x: f32, y: f32| yard + half * Vec2::new(x, y);
        // The quay and the yard first, so that their rows are closed.
        let quay = [
            Vec2::new(SIDES[0] + 6.0, SHELF_Y),
            Vec2::new(SIDES[1] - 20.0, SHELF_Y),
        ];
        self.vaults(&quay, 0.0, &[1.0], 0.75, &mut taken);
        for (a, b) in [
            (corner(-1.0, 1.0), corner(1.0, 1.0)),
            (corner(1.0, 1.0), corner(1.0, -1.0)),
            (corner(1.0, -1.0), corner(-1.0, -1.0)),
            (corner(-1.0, -1.0), corner(-1.0, 1.0)),
        ] {
            self.vaults(&[a, b], 0.0, &[1.0], 0.5, &mut taken);
        }
        let ways = |from: f32, to: f32, at: &dyn Fn(f32) -> Vec2| -> Vec<Vec2> {
            let n = ((to - from) / 8.0).ceil() as usize;
            (0..=n)
                .map(|i| at(from + (to - from) * i as f32 / n as f32))
                .collect()
        };
        for k in LANES {
            let line = ways(SHELF_Y, lane_end(k) + 14.0, &|y| lane(k, y));
            let tall = if k == 0 { 0.45 } else { 0.10 };
            self.vaults(&line, lane_half(k), &[-1.0, 1.0], tall, &mut taken);
        }
        for v in JOINTS {
            let (lo, hi) = joined(v);
            let line = ways(lane(lo, v).x, lane(hi, v).x, &|x| joint(v, x));
            self.vaults(&line, JOINT_HALF_M, &[-1.0, 1.0], 0.06, &mut taken);
        }
        self.lanes_of_the_crypts();
        self.quay_of_the_crypts();
        self.slave_yard();
        self.mole();
        self.watch();
    }

    /// Houses along a line, `half` away from it, `tall` of them with a floor above the rock.
    fn vaults(&mut self, line: &[Vec2], half: f32, sides: &[f32], tall: f32, taken: &mut Taken) {
        let line = Course::new(line);
        for &side in sides {
            let mut s = 0.0;
            while s < line.length() {
                let mut dice = Dice::at(self.world, line.point(s) * side, 0x5C71);
                let wide = dice.range(6.4, 10.4);
                let mid = s + wide * 0.5;
                if mid > line.length() {
                    break;
                }
                let n = line.along(mid).perp() * side;
                // Shorter where another lane is close behind.
                let deep = [HOUSE_M, 8.0].into_iter().find_map(|deep| {
                    let lot = Lot {
                        c: line.point(mid) + n * (half + deep * 0.5),
                        half: Vec2::new(wide * 0.5, deep * 0.5),
                        yaw: n.y.atan2(n.x) - FRAC_PI_2,
                    };
                    let [a, b, c, d] = lot.corners();
                    let clear = [a, b, (a + b) * 0.5, lot.c, c, d]
                        .iter()
                        .all(|&p| street(p) > -0.35);
                    (clear && !taken.hits(&lot)).then_some((lot, (a + b) * 0.5))
                });
                let Some((lot, door)) = deep else {
                    s += 0.8;
                    continue;
                };
                s += wide;
                let floor = self.z(door - n * 0.6);
                let rim = shelf(lot.c);
                if rim - floor < 2.3 {
                    continue;
                }
                taken.add(lot);
                self.vault(lot, floor, rim, dice.unit() < tall, &mut dice);
            }
        }
    }

    fn vault(&mut self, lot: Lot, floor: f32, rim: f32, tall: bool, dice: &mut Dice) {
        let style = &self.city.plan.style;
        let tone = dice.range(0.88, 1.10);
        let paint = dice.pick(&style.houses).map(|c| c * tone);
        let crust = dice.pick(&style.roofs).map(|c| c * tone);
        let up = if tall { rim + STOREY_M - 0.3 } else { rim };
        self.block(lot, floor - 0.8, up, Shape::Box, style.front, paint, 8);
        // The vault is the upper part of a lying cylinder; crem has rounded it.
        let w = lot.half.x;
        let rise = (w * dice.range(0.58, 0.82)).min(3.2);
        let r = w * 0.985;
        let x = Vec2::from_angle(lot.yaw);
        let inward = x.perp();
        let c = lot.c + inward * 0.1;
        // Most are crusted with crem, some have been scraped down to their stones.
        let (skin, crust) = match dice.unit() {
            d if d < 0.68 => (CREM, crust),
            d if d < 0.88 => (Material::FieldStone, crust.map(|c| c * 1.05)),
            _ => (ROCK, SLATE.map(|c| c * tone * 1.25)),
        };
        self.put(
            c.extend(up + rise - r),
            Quat::from_rotation_z(lot.yaw) * Quat::from_rotation_x(FRAC_PI_2),
            Vec3::new(r, r, lot.half.y - 0.15),
            Shape::Cylinder,
            skin,
            crust,
            6,
        );
        let brow = Lot {
            c: lot.c - inward * (lot.half.y + 0.04),
            half: Vec2::new(w, 0.22),
            yaw: lot.yaw,
        };
        self.block(brow, up - 0.28, up + 0.1, Shape::Box, CREM, crust, 9);
        if dice.unit() < 0.6 {
            let at = lot.c + inward * lot.half.y * 0.5 + x * w * dice.range(-0.3, 0.3);
            let flue = Lot {
                c: at,
                half: Vec2::splat(0.42),
                yaw: lot.yaw,
            };
            let top = up + rise + dice.range(0.7, 1.5);
            self.block(flue, up, top, Shape::Box, ROCK, SLATE, 9);
        }
        if dice.unit() < 0.16 {
            // A hatch and a cloth over the door.
            let cloth = dice.pick(&style.cloth);
            let from = (lot.c - inward * lot.half.y).extend(floor + 2.75);
            let to = (lot.c - inward * (lot.half.y + 1.3)).extend(floor + 2.35);
            let half = dice.range(1.0, 1.7);
            self.sloped(
                from,
                to,
                half,
                0.05,
                Shape::Box,
                Material::Canvas,
                cloth,
                10,
            );
        }
    }

    fn lanes_of_the_crypts(&mut self) {
        for k in LANES {
            let end = lane_end(k);
            let mut y = 20.0;
            let mut i = 0;
            while y < end - 12.0 {
                let p = lane(k, y);
                let along = (lane(k, y + 2.0) - lane(k, y - 2.0)).normalize();
                let mut dice = Dice::at(self.world, p, 0x5C72);
                let half = lane_half(k);
                let whole = [-1.0f32, 1.0]
                    .iter()
                    .all(|side| street(p + along.perp() * side * (half + 3.0)) > 2.0);
                if k == 0 && whole {
                    let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                    self.lamp(p + along.perp() * side * (half - 0.7), 2.9);
                } else if whole && dice.unit() < 0.42 {
                    // A slab of stone from roof to roof.
                    let z = shelf(p) + 0.45;
                    let slab = Lot {
                        c: p,
                        half: Vec2::new(half + 1.6, dice.range(0.8, 1.4)),
                        yaw: along.perp().to_angle(),
                    };
                    self.block(slab, z - 0.4, z, Shape::Box, CREM, GREY, 8);
                }
                y += dice.range(26.0, 44.0);
                i += 1;
            }
        }
    }

    fn quay_of_the_crypts(&mut self) {
        const PIECE_M: f32 = 12.0;
        let n = ((SIDES[1] - SIDES[0]) / PIECE_M) as i32;
        for i in 0..n {
            let x = SIDES[0] + (i as f32 + 0.5) * PIECE_M;
            let mut dice = Dice::at(self.world, Vec2::new(x, QUAY_Y), 0x5C73);
            let tone = dice.range(0.9, 1.05);
            let wall = upright(Vec2::new(x, QUAY_Y - 0.6), PIECE_M * 0.505, 2.4);
            let top = QUAY_Z + dice.range(0.05, 0.2);
            self.block(
                wall,
                -9.5,
                top,
                Shape::Box,
                ROCK,
                SLATE.map(|c| c * tone),
                6,
            );
            for off in [-3.0f32, 3.0] {
                let post = Vec2::new(x + off, QUAY_Y - 1.7);
                self.column(post, QUAY_Z, QUAY_Z + 0.85, (0.24, 0.3), WOOD, TAR, 11);
            }
            if i % 4 == 1 {
                self.lamp(Vec2::new(x, QUAY_Y + 3.2), 3.4);
            }
            if i % 9 == 4 {
                self.crane(Vec2::new(x, QUAY_Y + 3.6), Vec2::NEG_Y);
            }
            if dice.unit() < 0.72 {
                self.cargo(Vec2::new(x, QUAY_Y + dice.range(8.0, 14.0)), &mut dice);
            }
            if (4..n - 6).contains(&i) && dice.unit() < 0.5 {
                self.stall(Vec2::new(x, SHELF_Y - dice.range(9.0, 13.0)), 0.0);
            }
        }
    }

    /// Crates and barrels, some of them under a cloth.
    fn cargo(&mut self, p: Vec2, dice: &mut Dice) {
        let z = self.z(p);
        let yaw = dice.range(-0.25, 0.25);
        let turn = Vec2::from_angle(yaw);
        for (x, y) in [
            (-1.4f32, -0.8f32),
            (0.1, -0.9),
            (1.5, -0.7),
            (-0.9, 0.8),
            (0.7, 0.9),
        ] {
            if dice.unit() < 0.22 {
                continue;
            }
            let c = p + turn.rotate(Vec2::new(x, y));
            let tint = [0.86, 0.74, 0.58].map(|c| c * dice.range(0.7, 1.05));
            if dice.unit() < 0.35 {
                self.column(c, z, z + 1.1, (0.42, 0.42), WOOD, tint, 11);
                continue;
            }
            let mut z = z;
            for size in [dice.range(0.5, 0.7), dice.range(0.36, 0.5)] {
                let crate_ = Lot {
                    c,
                    half: Vec2::splat(size),
                    yaw: yaw + dice.range(-0.15, 0.15),
                };
                self.block(crate_, z, z + size * 1.8, Shape::Box, WOOD, tint, 11);
                z += size * 1.8;
                if dice.unit() < 0.55 {
                    break;
                }
            }
        }
    }

    /// The block in the middle, and pens with a roof along two sides.
    fn slave_yard(&mut self) {
        let (c, half) = YARD;
        let z = self.z(c);
        for (k, by) in [2.0f32, 1.0, 0.0].into_iter().enumerate() {
            let step = upright(c, 5.2 + by * 0.5, 3.4 + by * 0.5);
            let top = z + 0.4 * (k + 1) as f32;
            self.block(step, z - 0.6, top, Shape::Box, ROCK, GREY, 8);
        }
        for x in [-4.4f32, 4.4] {
            let post = c + Vec2::new(x, 2.6);
            self.column(post, z, z + 4.4, (0.16, 0.13), WOOD, TAR, 9);
        }
        let beam = upright(c + Vec2::Y * 2.6, 4.9, 0.12);
        self.block(beam, z + 4.1, z + 4.4, Shape::Box, WOOD, TAR, 9);
        const PEN_M: f32 = 7.0;
        for side in [-1.0f32, 1.0] {
            let y = c.y + side * (half.y - 3.6);
            for k in [-4, -3, -2, 2, 3, 4] {
                let x = c.x + k as f32 * PEN_M;
                if (x - c.x).abs() + PEN_M * 0.5 > half.x - 1.0 {
                    continue;
                }
                let fence = |at: Vec2, hx: f32, hy: f32| upright(at, hx, hy);
                let inner = y - side * 2.6;
                let bars = Shape::Balustrade;
                let front = fence(Vec2::new(x, inner), PEN_M * 0.5, 0.09);
                self.block(front, z - 0.1, z + 2.2, bars, WOOD, TAR, 9);
                for end in [-0.5f32, 0.5] {
                    let at = Vec2::new(x + end * PEN_M, y);
                    let rail = Lot {
                        yaw: FRAC_PI_2,
                        ..fence(at, 2.6, 0.09)
                    };
                    self.block(rail, z - 0.1, z + 2.2, bars, WOOD, TAR, 9);
                    let post = Vec2::new(at.x, inner);
                    self.column(post, z - 0.3, z + 2.7, (0.13, 0.13), WOOD, TAR, 10);
                }
                let (from, to) = (y - side * 2.9, y + side * 3.2);
                self.sloped(
                    Vec3::new(x, from, z + 2.7),
                    Vec3::new(x, to, z + 3.1),
                    PEN_M * 0.52,
                    0.12,
                    Shape::Box,
                    WOOD,
                    TAR.map(|c| c * 1.3),
                    8,
                );
            }
        }
        for (x, y) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            self.lamp(c + Vec2::new(x * 9.0, y * 6.5), 3.2);
        }
    }

    /// Boulders along both sides, a path on top and a round tower with a fire at the end.
    fn mole(&mut self) {
        let line = Course::new(&MOLE);
        let mut s = 14.0;
        while s < line.length() - 8.0 {
            let (p, x) = (line.point(s), line.along(s));
            let slab = Lot {
                c: p,
                half: Vec2::new(5.2, 3.0),
                yaw: x.to_angle(),
            };
            self.block(
                slab,
                MOLE_Z - 2.0,
                MOLE_Z + 0.25,
                Shape::Box,
                ROCK,
                SLATE,
                7,
            );
            for side in [-1.0f32, 1.0] {
                for row in 0..2 {
                    let mut dice = Dice::at(self.world, p * side, 0x5C74 + row);
                    let off = MOLE_HALF_M - 1.0 + 4.2 * row as f32 + dice.range(-0.8, 0.8);
                    let at = p + x.perp() * side * off + x * dice.range(-3.0, 3.0);
                    let r = dice.range(1.7, 3.1);
                    let up = [4.2f32, 1.2][row as usize] + dice.range(-0.7, 0.7);
                    self.put(
                        at.extend(up),
                        Quat::from_rotation_z(dice.range(0.0, TAU)),
                        Vec3::new(r, r * dice.range(0.7, 1.0), r * dice.range(0.7, 0.95)),
                        Shape::Rock,
                        ROCK,
                        [0.50, 0.51, 0.52].map(|c| c * dice.range(0.85, 1.1)),
                        8,
                    );
                }
            }
            s += 9.6;
        }
        let end = *MOLE.last().unwrap();
        self.beacon(end, MOLE_Z, 3.9, 15.0);
    }

    /// A thick round tower that narrows, with an open fire on top.
    fn beacon(&mut self, p: Vec2, z: f32, r: f32, high: f32) {
        self.column(p, z - 9.0, z + 1.0, (r + 4.0, r + 2.4), ROCK, SLATE, 6);
        self.column(p, z + 1.0, z + high, (r, r * 0.76), CREM, GREY, 5);
        let top = z + high;
        self.column(p, top, top + 0.7, (r * 0.98, r * 1.04), ROCK, SLATE, 6);
        self.column(
            p,
            top + 0.7,
            top + 1.5,
            (0.8, 1.3),
            Material::Bronze,
            [0.5; 3],
            9,
        );
        for k in 0..6 {
            let at = p + Vec2::from_angle(k as f32 / 6.0 * TAU) * r * 0.86;
            self.column(at, top + 0.7, top + 3.6, (0.24, 0.24), ROCK, SLATE, 9);
        }
        self.column(p, top + 3.6, top + 5.2, (r * 1.16, 0.3), ROCK, SLATE, 6);
        let door = Lot {
            c: p + Vec2::Y * (r - 0.12),
            half: Vec2::new(0.8, 0.3),
            yaw: 0.0,
        };
        self.block(door, z + 0.9, z + 3.2, Shape::Box, WOOD, TAR, 10);
    }

    /// The harbourmaster's house, the only one that stands on the rock, on the bank beside the harbour.
    fn watch(&mut self) {
        let c = Vec2::new(424.0, 6.0);
        let (lo, hi) = self.span(&upright(c, 10.0, 8.0));
        let front = Material::Facade;
        let hall = upright(c, 10.0, 7.0);
        self.block(hall, lo - 1.5, hi + 7.0, Shape::Box, front, GREY, 6);
        let roof = upright(c, 10.4, 7.4);
        self.block(roof, hi + 7.0, hi + 10.0, Shape::HipRoof, CREM, SLATE, 6);
        self.beacon(c + Vec2::new(17.0, 0.0), hi, 5.0, 19.0);
    }
}
