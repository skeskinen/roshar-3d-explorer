//! Parts that the landmarks of several cities are put together from.

use super::*;

pub(super) type Tint = [f32; 3];
pub(super) const BRONZE: Tint = [0.94, 0.78, 0.44];
const LAMPLIGHT: Tint = [1.0, 0.74, 0.40];

/// Colours of a bazaar.
const DYES: [Tint; 7] = [
    [0.86, 0.30, 0.12],
    [0.94, 0.66, 0.14],
    [0.10, 0.42, 0.46],
    [0.72, 0.12, 0.24],
    [0.96, 0.90, 0.76],
    [0.36, 0.20, 0.50],
    [0.20, 0.52, 0.30],
];

impl Builder<'_> {
    /// A small boat with an awning over its middle, or a load. `p` is at the height of the water.
    pub(super) fn boat(&mut self, p: Vec3, yaw: f32, dice: &mut Dice) {
        let beam = 1.05;
        let half = Vec3::new(dice.range(3.2, 4.6), beam, 0.75);
        let turn = if dice.unit() < 0.5 { 0.0 } else { TAU * 0.5 };
        let off = Vec2::from_angle(yaw).perp() * dice.range(-1.6, 1.6);
        let rot = Quat::from_rotation_z(yaw + turn);
        let at = (p.truncate() + off).extend(p.z + 0.32);
        let wood = dice.pick(&[[0.66, 0.46, 0.30], [0.42, 0.32, 0.26], [0.80, 0.60, 0.30]]);
        self.put(at, rot, half, Shape::Hull, Material::Timber, wood, 9);
        let load = Lot {
            c: at.truncate(),
            half: Vec2::new(half.x * 0.36, beam * 0.72),
            yaw,
        };
        let cloth = dice.pick(&[[0.90, 0.70, 0.26], [0.70, 0.24, 0.20], [0.92, 0.88, 0.76]]);
        let z = p.z + 0.9;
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

    /// A dome on a short neck, with a ball and a spike on its tip.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bulb(
        &mut self,
        p: Vec2,
        z: f32,
        r: f32,
        high: f32,
        m: Material,
        tint: Tint,
        lod: u8,
    ) {
        let neck = high * 0.05;
        let ring = (r * 0.98, r * 0.92);
        self.column(p, z, z + neck, ring, Material::PaleLimestone, PALE, lod + 1);
        let half = Vec3::new(r, r, (high - neck) * 0.5);
        let at = p.extend(z + neck + half.z);
        self.put(at, Quat::IDENTITY, half, Shape::Bulb, m, tint, lod);
        let tip = z + high;
        self.column(
            p,
            tip - high * 0.12,
            tip + high * 0.14,
            (r * 0.028, 0.02),
            Material::Bronze,
            BRONZE,
            lod + 2,
        );
        let ball = Vec3::splat(r * 0.055);
        self.put(
            p.extend(tip + high * 0.03),
            Quat::IDENTITY,
            ball,
            Shape::Rock,
            Material::Bronze,
            BRONZE,
            lod + 3,
        );
    }

    /// Open arches in a circle, from `z0` to the top of the wall over them at `z1`. `open` tells which
    /// directions are left out.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn arcade(
        &mut self,
        c: Vec2,
        r: f32,
        z: (f32, f32),
        bays: usize,
        thick: f32,
        tint: Tint,
        lod: u8,
        open: impl Fn(f32) -> bool,
    ) {
        let wide = r * TAU / bays as f32;
        let m = Material::PaleLimestone;
        let pier = wide * 0.13;
        // The opening is as wide as the bay less its piers, its arch a half circle.
        let arch = wide * 0.5;
        let spring = z.1 - wide * 0.08 - arch;
        for i in 0..bays {
            let a = (i as f32 + 0.5) / bays as f32 * TAU;
            if open(a) {
                continue;
            }
            let on = |turn: f32| Lot {
                c: c + Vec2::from_angle(a + turn) * r,
                half: Vec2::new(pier, thick),
                yaw: a + turn + FRAC_PI_2,
            };
            let step = 0.5 / bays as f32 * TAU;
            self.block(on(-step), z.0, z.1, Shape::Box, m, tint, lod + 1);
            if open(a + 2.0 * step) {
                self.block(on(step), z.0, z.1, Shape::Box, m, tint, lod + 1);
            }
            let top = Lot {
                half: Vec2::new(wide * 0.5, thick * 0.92),
                ..on(0.0)
            };
            self.block(top, spring, spring + arch, Shape::Arch, m, tint, lod);
            let beam = Lot {
                half: Vec2::new(wide * 0.52, thick * 1.12),
                ..on(0.0)
            };
            let light = tint.map(|c| c * 1.08);
            self.block(beam, spring + arch, z.1, Shape::Box, m, light, lod);
        }
    }

    /// A mast and a boom that reaches out along `out`.
    pub(super) fn crane(&mut self, p: Vec2, out: Vec2) {
        let z = self.z(p);
        let wood = Material::Timber;
        self.column(p, z - 1.0, z + 9.0, (0.5, 0.36), wood, [0.6; 3], 8);
        let tip = (p + out * 9.5).extend(z + 11.5);
        let foot = p.extend(z + 6.0);
        self.sloped(foot, tip, 0.22, 0.45, Shape::Box, wood, [0.62; 3], 8);
        let stay = p.extend(z + 9.0);
        self.sloped(stay, tip, 0.05, 0.1, Shape::Box, wood, [0.5; 3], 10);
        let rope = Lot {
            c: tip.truncate(),
            half: Vec2::splat(0.05),
            yaw: 0.0,
        };
        self.block(rope, z + 1.0, tip.z, Shape::Box, wood, [0.5; 3], 10);
    }

    /// A sphere on a bronze post.
    pub(super) fn lamp(&mut self, p: Vec2, high: f32) {
        let z = self.z(p);
        let m = Material::Bronze;
        self.column(p, z - 0.5, z + high, (0.17, 0.11), m, BRONZE, 11);
        self.put(
            p.extend(z + high + 0.4),
            Quat::IDENTITY,
            Vec3::new(0.36, 0.36, 0.5),
            Shape::Rock,
            Material::StormlightGlass,
            LAMPLIGHT,
            10,
        );
    }

    /// A counter with goods under a cloth on four posts, facing along `yaw`.
    pub(super) fn stall(&mut self, p: Vec2, yaw: f32) {
        let mut dice = Dice::at(self.world, p, 0x4B21);
        let z = self.z(p);
        let half = Vec2::new(dice.range(1.9, 2.7), dice.range(1.5, 2.0));
        let place = |x: f32, y: f32, hx: f32, hy: f32| Lot {
            c: p + Vec2::from_angle(yaw).rotate(Vec2::new(x, y)),
            half: Vec2::new(hx, hy),
            yaw,
        };
        let wood = Material::Timber;
        let desk = place(0.0, -half.y * 0.5, half.x * 0.85, 0.45);
        self.block(desk, z - 0.4, z + 0.95, Shape::Box, wood, [0.9; 3], 11);
        self.wares(&desk, z + 0.95, &mut dice);
        let up = z + dice.range(2.4, 3.0);
        for (x, y) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let at = place(x * half.x * 0.94, y * half.y * 0.94, 0.0, 0.0).c;
            self.column(at, z - 0.4, up + 0.1, (0.06, 0.06), wood, [0.7; 3], 12);
        }
        let cloth = dice.pick(&DYES);
        let shape = match dice.unit() < 0.5 {
            true => Shape::GableRoof,
            false => Shape::HipRoof,
        };
        let over = place(0.0, 0.0, half.x * 1.12, half.y * 1.12);
        let high = dice.range(0.6, 1.1);
        self.block(over, up, up + high, shape, Material::Canvas, cloth, 9);
    }

    /// What is for sale on a counter whose top is at `z`: bread and roots in trays, bolts of cloth, jars, heaped baskets.
    pub(super) fn wares(&mut self, table: &Lot, z: f32, dice: &mut Dice) {
        const LOD: u8 = 12;
        const CROPS: [Tint; 5] = [
            [0.62, 0.40, 0.20],
            [0.78, 0.60, 0.24],
            [0.56, 0.16, 0.12],
            [0.42, 0.50, 0.20],
            [0.44, 0.24, 0.40],
        ];
        let wood = [0.80, 0.68, 0.52];
        let turn = Quat::from_rotation_z(table.yaw);
        let count = (table.half.x / 0.52).floor().max(1.0) as i32;
        let wide = table.half.x / count as f32;
        for k in 0..count {
            let c = Vec2::new((2 * k + 1 - count) as f32 * wide, 0.0);
            let at =
                |x: f32, y: f32| table.c + (turn * (c + Vec2::new(x, y)).extend(0.0)).truncate();
            match (dice.unit() * 5.5) as u32 {
                0 | 1 => {
                    let tray = Lot {
                        c: at(0.0, 0.0),
                        half: Vec2::new(wide * 0.78, table.half.y * 0.74),
                        yaw: table.yaw,
                    };
                    let edge = z + dice.range(0.08, 0.14);
                    self.block(tray, z, edge, Shape::Box, Material::Timber, wood, LOD);
                    let tint = dice.pick(&CROPS);
                    let long = dice.range(1.0, 1.7);
                    let r = tray.half.x / 3.3;
                    for (i, j) in (-1..=1).flat_map(|i| (-1..=1).map(move |j| (i, j))) {
                        let p = at(i as f32 * r * 2.05, j as f32 * tray.half.y * 0.6);
                        let half = Vec3::new(r / long.sqrt(), r, r * 0.42) * dice.range(0.85, 1.0);
                        let rot = turn * Quat::from_rotation_z(dice.range(-0.3, 0.3));
                        let shape = Shape::Dome;
                        self.put(
                            p.extend(edge + half.z),
                            rot,
                            half,
                            shape,
                            Material::Canvas,
                            tint,
                            LOD,
                        );
                    }
                }
                2 => {
                    // Bolts of cloth, two below and one on top.
                    let r = 0.095;
                    for (y, up) in [(-0.2f32, 0.0), (0.02, 0.0), (-0.09, 1.0)] {
                        let half = Vec3::new(wide * 0.82, r, r);
                        let pos = at(0.0, y).extend(z + r * (1.0 + 1.9 * up));
                        let dye = dice.pick(&DYES);
                        self.put(pos, turn, half, Shape::Box, Material::Canvas, dye, LOD);
                    }
                }
                3 => {
                    let glaze =
                        dice.pick(&[[0.70, 0.42, 0.28], [0.34, 0.48, 0.52], [0.86, 0.80, 0.68]]);
                    for x in [-0.52f32, 0.0, 0.52] {
                        let (r, h) = (dice.range(0.09, 0.14), dice.range(0.20, 0.42));
                        let p = at(x * wide, dice.range(-0.14, 0.14));
                        let clay = Material::OchrePlaster;
                        self.column(p, z, z + h * 0.7, (r * 0.72, r), clay, glaze, LOD);
                        self.column(p, z + h * 0.7, z + h, (r, r * 0.5), clay, glaze, LOD);
                    }
                }
                _ => {
                    let (r, p) = ((wide * 0.72).min(0.32), at(0.0, dice.range(-0.08, 0.08)));
                    self.column(p, z, z + 0.20, (r * 0.78, r), Material::Lattice, wood, LOD);
                    let heap = Vec3::new(r * 0.92, r * 0.92, dice.range(0.05, 0.10));
                    let tint = dice.pick(&CROPS);
                    let shape = Shape::Dome;
                    let pos = p.extend(z + 0.20 + heap.z);
                    self.put(pos, turn, heap, shape, Material::Canvas, tint, LOD);
                }
            }
        }
    }

    /// Cloth over the door of a house, and over its flat roof.
    pub(super) fn awnings(&mut self, lot: &Lot, floor: f32, eaves: f32, dice: &mut Dice) {
        let cloth = self.city.plan.style.cloth.clone();
        let (over_door, over_roof) = (dice.unit() < 0.34, dice.unit() < 0.22);
        let turn = Quat::from_rotation_z(lot.yaw);
        if over_door {
            let half = Vec3::new(lot.half.x * dice.range(0.35, 0.8), 1.15, 0.05);
            let at = turn * Vec3::new(0.0, -lot.half.y - 1.0, 0.0);
            let pos = lot.c.extend(floor + 2.75) + at;
            let rot = turn * Quat::from_rotation_x(0.32);
            let dye = dice.pick(&cloth);
            self.put(pos, rot, half, Shape::Box, Material::Canvas, dye, 10);
        }
        if over_roof && eaves - floor > STOREY_M * 1.5 {
            let half = lot.half * dice.range(0.35, 0.6);
            let side = (lot.half - half) * 0.8;
            let c = lot.c + Vec2::from_angle(lot.yaw).rotate(Vec2::new(-side.x, side.y));
            let tent = Lot { c, half, ..*lot };
            let dye = dice.pick(&cloth);
            let z = eaves + 2.6;
            self.block(tent, z, z + 0.12, Shape::Box, Material::Canvas, dye, 10);
            for p in tent.corners() {
                let p = p.lerp(c, 0.06);
                let wood = Material::Timber;
                self.column(p, eaves + 0.4, z, (0.06, 0.06), wood, [0.7; 3], 12);
            }
        }
    }
}
