//! What stands and hangs before a house on its side to the street: steps up to the doors, hoods, signs, lamps,
//! benches, barrels, plants in pots and creepers.

use super::parts::{BRONZE, Tint};
use super::*;

const WOOD: Material = Material::Timber;
/// Only seen from near by, so that a city can have many.
pub(crate) const NEAR: u8 = 13;
const LAMPLIGHT: Tint = [1.0, 0.74, 0.40];
const GREENS: [Tint; 4] = [
    [0.42, 0.72, 0.26],
    [0.30, 0.56, 0.24],
    [0.62, 0.74, 0.28],
    [0.30, 0.60, 0.46],
];

/// The side of a house to the street, with its bays as `solid.wgsl` lays them out on the wall.
struct Front {
    lot: Lot,
    floor: f32,
    bays: usize,
    /// Of the first bay in the texture, where every other one has a door on the ground floor.
    shift: usize,
}

impl Front {
    fn new(lot: Lot, floor: f32, eaves: f32) -> Self {
        let high = (eaves - floor) * 0.5;
        Self {
            lot,
            floor,
            bays: (lot.half.x * 2.0 / 3.0).round().max(1.0) as usize,
            shift: ((lot.half.x * 7.31 + high * 3.17).fract() * 4.0) as usize,
        }
    }

    fn is_door(&self, bay: usize) -> bool {
        (bay + self.shift).is_multiple_of(2)
    }

    /// Along the wall from its middle to the middle of a bay.
    fn along(&self, bay: usize) -> f32 {
        ((bay as f32 + 0.5) / self.bays as f32 * 2.0 - 1.0) * self.lot.half.x
    }

    /// Something so far along the wall and before it, turned with the house.
    fn at(&self, x: f32, out: f32, hx: f32, hy: f32) -> Lot {
        let off = Vec2::new(x, -self.lot.half.y - out);
        Lot {
            c: self.lot.c + Vec2::from_angle(self.lot.yaw).rotate(off),
            half: Vec2::new(hx, hy),
            yaw: self.lot.yaw,
        }
    }
}

impl Builder<'_> {
    /// A house that stands at a street, on its side of local -y.
    pub(super) fn town_house(&mut self, lot: Lot, storeys: u32, dice: &mut Dice) {
        let floor = self.house(lot, storeys, dice);
        // Nobody keeps the doors of a burnt town.
        if self.city.plan.style.burnt > 0.0 {
            return;
        }
        let eaves = floor + storeys as f32 * STOREY_M;
        let front = Front::new(lot, floor, eaves);
        let mut dice = Dice::at(self.world, lot.c, 0x4B31);
        let trade = dice.unit();
        // Narrow streets are left free for the carts.
        let across = |x: f32, out: f32| {
            let p = self.city.plan.center + front.at(x, out, 0.0, 0.0).c.as_dvec2();
            self.city.within(p) != CityGround::Yard
        };
        let wide: Vec<bool> = (0..front.bays)
            .map(|bay| {
                [3.0, 5.0, 7.0]
                    .iter()
                    .all(|&out| across(front.along(bay), out))
            })
            .collect();
        for (bay, wide) in wide.into_iter().enumerate() {
            if front.is_door(bay) {
                self.doorway(&front, bay, trade < 0.4, &mut dice);
            } else if wide && dice.unit() < 0.55 {
                self.by_the_wall(&front, bay, trade, &mut dice);
            }
        }
        if dice.unit() < 0.10 {
            self.creeper(&front, eaves, &mut dice);
        }
    }

    fn doorway(&mut self, f: &Front, bay: usize, trades: bool, dice: &mut Dice) {
        let x = f.along(bay);
        let stone = Material::FieldStone;
        let ground = self.z(f.at(x, 0.9, 0.0, 0.0).c);
        let sill = f.floor + 0.12;
        let steps = ((sill - ground) / 0.19).ceil().clamp(0.0, 6.0);
        let rise = ((sill - ground) / steps.max(1.0)).max(0.19);
        for k in 0..steps as usize {
            let deep = 0.32 * (k + 1) as f32;
            let top = sill - rise * k as f32;
            let step = f.at(x, deep * 0.5, 0.78, deep * 0.5);
            let tint = [0.92, 0.89, 0.84];
            self.block(step, ground - 0.5, top, Shape::Box, stone, tint, NEAR);
        }
        let turn = Quat::from_rotation_z(f.lot.yaw);
        let cloth = !self.city.plan.style.cloth.is_empty();
        if !cloth && dice.unit() < 0.4 {
            let roof = dice.pick(&self.city.plan.style.roofs);
            let hood = f.at(x, 0.38, 0.0, 0.0).c.extend(f.floor + 2.66);
            let half = Vec3::new(0.86, 0.52, 0.045);
            let rot = turn * Quat::from_rotation_x(0.42);
            self.put(hood, rot, half, Shape::Box, Material::StormRoof, roof, NEAR);
            for side in [-0.7f32, 0.7] {
                let from = f.at(x + side, 0.0, 0.0, 0.0).c.extend(f.floor + 2.05);
                let to = f.at(x + side, 0.36, 0.0, 0.0).c.extend(f.floor + 2.36);
                self.sloped(from, to, 0.04, 0.08, Shape::Box, WOOD, [0.7; 3], NEAR);
            }
        }
        // Beside the door, towards the wall on the side away from the corner.
        let beside = x - 0.95 * x.signum();
        if trades && dice.unit() < 0.7 {
            let up = f.floor + 2.95;
            let bar = f.at(beside, 0.5, 0.03, 0.5);
            self.block(bar, up, up + 0.06, Shape::Box, WOOD, [0.4; 3], NEAR);
            let paint = dice.pick(&[
                [0.72, 0.26, 0.20],
                [0.24, 0.42, 0.62],
                [0.86, 0.68, 0.30],
                [0.30, 0.50, 0.36],
                [0.88, 0.84, 0.74],
            ]);
            let board = f.at(beside, 0.56, 0.035, 0.36);
            let m = Material::OchrePlaster;
            if dice.unit() < 0.35 {
                let rot = turn * Quat::from_rotation_y(FRAC_PI_2);
                let at = board.c.extend(up - 0.42);
                self.put(
                    at,
                    rot,
                    Vec3::new(0.36, 0.36, 0.035),
                    Shape::Cylinder,
                    m,
                    paint,
                    NEAR,
                );
            } else {
                self.block(board, up - 0.62, up - 0.06, Shape::Box, m, paint, NEAR);
            }
        } else if dice.unit() < 0.16 {
            // A sphere in a cage of bronze.
            let at = f.at(beside, 0.42, 0.0, 0.0).c;
            let bar = f.at(beside, 0.22, 0.03, 0.22);
            let up = f.floor + 2.5;
            self.block(
                bar,
                up + 0.26,
                up + 0.31,
                Shape::Box,
                Material::Bronze,
                BRONZE,
                NEAR,
            );
            let glow = Material::StormlightGlass;
            let half = Vec3::new(0.15, 0.15, 0.20);
            let still = Quat::IDENTITY;
            self.put(
                at.extend(up),
                still,
                half,
                Shape::Rock,
                glow,
                LAMPLIGHT,
                NEAR,
            );
            self.column(
                at,
                up + 0.17,
                up + 0.30,
                (0.19, 0.05),
                Material::Bronze,
                BRONZE,
                NEAR,
            );
        }
    }

    /// Under a window on the ground floor.
    fn by_the_wall(&mut self, f: &Front, bay: usize, trade: f32, dice: &mut Dice) {
        let x = f.along(bay) + dice.range(-0.35, 0.35);
        let ground = |b: &Self, x: f32| b.z(f.at(x, 0.5, 0.0, 0.0).c);
        let z = ground(self, x);
        // What stands there must not stand in the air on a steep street.
        if (ground(self, x + 0.8) - ground(self, x - 0.8)).abs() > 0.3 || f.floor - z > 1.3 {
            return;
        }
        let wood = |dice: &mut Dice| [0.92, 0.80, 0.66].map(|c| c * dice.range(0.7, 1.15));
        match dice.unit() {
            // A bench, on which people sit.
            u if u < 0.24 => {
                let tint = wood(dice);
                let seat = f.at(x, 0.42, 0.85, 0.19);
                self.block(seat, z + 0.40, z + 0.47, Shape::Box, WOOD, tint, NEAR);
                for side in [-0.66f32, 0.66] {
                    let leg = f.at(x + side, 0.42, 0.05, 0.16);
                    self.block(leg, z - 0.3, z + 0.40, Shape::Box, WOOD, tint, NEAR);
                }
            }
            // Barrels and crates where someone trades.
            u if u < 0.60 && trade < 0.4 => {
                for k in 0..1 + (dice.unit() * 3.0) as usize {
                    let x = x + (k as f32 - 0.7) * 0.72;
                    let tint = wood(dice);
                    if dice.unit() < 0.5 {
                        let r = dice.range(0.25, 0.31);
                        let p = f.at(x, 0.42, 0.0, 0.0).c;
                        let (mid, top) = (z + r * 1.4, z + r * 2.8);
                        self.column(p, z - 0.2, mid, (r * 0.86, r), WOOD, tint, NEAR);
                        self.column(p, mid, top, (r, r * 0.86), WOOD, tint, NEAR);
                    } else {
                        let r = dice.range(0.22, 0.33);
                        let mut chest = f.at(x, 0.45, r, r * 0.9);
                        chest.yaw += dice.range(-0.12, 0.12);
                        let top = z + r * 1.7;
                        self.block(chest, z - 0.2, top, Shape::Box, WOOD, tint, NEAR);
                    }
                }
            }
            // Plants in pots, or in a trough.
            _ => {
                let clay = dice.pick(&[[0.80, 0.46, 0.32], [0.66, 0.60, 0.54], [0.46, 0.56, 0.58]]);
                let green = dice.pick(&GREENS);
                let m = Material::OchrePlaster;
                if dice.unit() < 0.4 {
                    let trough = f.at(x, 0.32, 0.72, 0.17);
                    let stone = Material::FieldStone;
                    self.block(trough, z - 0.2, z + 0.42, Shape::Box, stone, [0.9; 3], NEAR);
                    for side in [-0.34f32, 0.34] {
                        let p = f.at(x + side, 0.32, 0.0, 0.0).c;
                        self.leaves(p.extend(z + 0.40), dice.range(0.32, 0.42), green, dice);
                    }
                } else {
                    for k in 0..1 + (dice.unit() * 2.0) as usize {
                        let r = dice.range(0.17, 0.27);
                        let p = f.at(x + k as f32 * 0.62, 0.38, 0.0, 0.0).c;
                        let top = z + r * 1.9;
                        self.column(p, z - 0.1, top, (r * 0.72, r), m, clay, NEAR);
                        self.leaves(p.extend(top - 0.03), r * 1.7, green, dice);
                    }
                }
            }
        }
    }

    fn leaves(&mut self, at: Vec3, wide: f32, green: Tint, dice: &mut Dice) {
        let high = wide * dice.range(0.7, 1.1);
        let tint = green.map(|c| c * dice.range(0.85, 1.15));
        let rot = Quat::from_rotation_z(dice.range(0.0, TAU));
        let half = Vec3::new(wide, wide, high);
        let m = Material::Canvas;
        self.put(at + Vec3::Z * high, rot, half, Shape::Fronds, m, tint, NEAR);
    }

    /// It holds on to the wall and hangs from under the eaves.
    fn creeper(&mut self, f: &Front, eaves: f32, dice: &mut Dice) {
        let wide = (f.lot.half.x * dice.range(0.3, 0.6)).min(2.6);
        let x = dice.range(-1.0, 1.0) * (f.lot.half.x - wide - 0.1).max(0.0);
        let high = (eaves - f.floor) * dice.range(0.22, 0.42);
        let half = Vec3::new(wide, 0.18, high);
        let at = f.at(x, 0.17, 0.0, 0.0).c.extend(eaves - 0.1 - high);
        let green = dice.pick(&GREENS).map(|c| c * 0.9);
        let turn = Quat::from_rotation_z(f.lot.yaw);
        self.put(at, turn, half, Shape::Vines, Material::Canvas, green, 11);
    }
}
