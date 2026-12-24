//! The shipyards of Klna, on the beach beside the town: three slipways with a ship in frames, one that is being
//! planked and one that waits for its masts, sheds for sawing, stacks of timber and shear legs to lift it. Which place
//! builds ships is from Dawnshard; how the yards look is ours.

use super::*;

const WOOD: Material = Material::Timber;
const FRESH: [f32; 3] = [1.18, 0.98, 0.72];
const GREY: [f32; 3] = [0.66, 0.60, 0.54];
/// Where the slips lie, east and north of the town's middle. They end in the water north of that.
const SLIPS: [Vec2; 3] = [
    Vec2::new(-452.0, 322.0),
    Vec2::new(-402.0, 320.0),
    Vec2::new(-352.0, 312.0),
];
const LONG_M: f32 = 92.0;

/// Where a ship stands on its slip: middle of the keel, the way of the bow, and its length.
#[derive(Clone, Copy)]
struct Berth {
    keel: Vec3,
    turn: Quat,
    long: f32,
}

impl Berth {
    fn at(&self, p: Vec3) -> Vec3 {
        self.keel + self.turn * p
    }

    /// Half the width of the hull at a height above the keel, `x` and `up` in shares of its size.
    fn side(&self, x: f32, up: f32) -> f32 {
        let full = 1.0 - x.abs().powf(if x > 0.0 { 2.4 } else { 4.0 });
        self.long * 0.135 * full.max(0.0).sqrt() * (1.0 - (1.0 - up).powi(3)).max(0.0)
    }
}

impl Builder<'_> {
    pub(super) fn shipyards(&mut self) {
        for (i, water) in SLIPS.into_iter().enumerate() {
            let berth = self.slip(water, [38.0, 46.0, 40.0][i]);
            match i {
                0 => self.frames(berth, 0.0),
                1 => self.frames(berth, 0.55),
                _ => self.hull(berth),
            }
            self.stage(berth, i);
        }
        for (x, y) in [(-478.0, 232.0), (-427.0, 226.0), (-376.0, 222.0)] {
            self.shed(Vec2::new(x, y));
        }
        for (k, (x, y)) in [
            (-427.0, 292.0),
            (-428.0, 268.0),
            (-377.0, 286.0),
            (-478.0, 268.0),
            (-478.0, 292.0),
            (-326.0, 268.0),
        ]
        .into_iter()
        .enumerate()
        {
            self.stack(Vec2::new(x, y), k);
        }
        self.shear_legs(Vec2::new(-427.5, 312.0));
        self.shear_legs(Vec2::new(-377.5, 306.0));
        // The kettles for pitch. Their smoke is in `world/spots/klna.toml`.
        for (x, y) in [(-430.0, 246.0), (-374.0, 248.0)] {
            let c = Vec2::new(x, y);
            let z = self.z(c);
            self.column(
                c,
                z - 0.4,
                z + 0.7,
                (1.5, 1.3),
                Material::FieldStone,
                [0.5; 3],
                9,
            );
            self.column(
                c,
                z + 0.6,
                z + 1.5,
                (0.9, 1.15),
                Material::DarkAshlar,
                [0.4; 3],
                9,
            );
        }
        // One that is finished lies on the water before the yards.
        let ship = roshar_pack::Ship {
            pos: Vec2::new(-402.0, 402.0),
            length_m: 44.0,
            yaw: 0.35,
            sails: false,
            tint: [0.86, 0.80, 0.68],
        };
        let out = &mut self.out.solids;
        crate::ships::emit(&ship, |s| out.push(s));
    }

    /// Two rails on sleepers down to the water, and where a ship of this length stands on them.
    fn slip(&mut self, near: Vec2, long: f32) -> Berth {
        let far = (0..30).map(|k| near + Vec2::Y * 2.0 * k as f32);
        let water = far.clone().find(|p| self.z(*p) < SEA_LEVEL_M - 0.8);
        let water = water.unwrap_or(near);
        let back = water - Vec2::Y * LONG_M;
        let end = water + Vec2::Y * 12.0;
        let low = SEA_LEVEL_M - 0.6;
        // Steep enough to lie on top of the beach everywhere.
        let high = (0..=16).map(|k| {
            let t = k as f32 / 20.0;
            (self.z(back.lerp(end, t)) + 0.75 - low * t) / (1.0 - t)
        });
        let high = high.fold(low, f32::max);
        let (a, b) = (back.extend(high), end.extend(low));
        for side in [-2.4f32, 2.4] {
            let off = Vec3::X * side;
            self.sloped(a + off, b + off, 0.42, 0.7, Shape::Box, WOOD, GREY, 7);
        }
        let n = 26;
        for i in 0..n {
            let p = a.lerp(b, (i as f32 + 0.5) / n as f32);
            let lot = Lot {
                c: p.truncate(),
                half: Vec2::new(4.2, 0.34),
                yaw: 0.0,
            };
            let foot = self.z(lot.c).min(p.z - 1.0) - 0.4;
            self.block(lot, foot, p.z - 0.55, Shape::Box, WOOD, [0.5; 3], 9);
        }
        let d = (b - a).normalize();
        let middle = a.lerp(b, 0.40);
        for i in 0..7 {
            // Blocks under the keel.
            let p = middle + d * long * (i as f32 / 6.0 - 0.5) * 0.84;
            let lot = Lot {
                c: p.truncate(),
                half: Vec2::new(1.1, 0.5),
                yaw: 0.0,
            };
            let foot = self.z(lot.c).min(p.z) - 0.4;
            self.block(lot, foot, p.z + 0.9, Shape::Box, WOOD, GREY, 8);
        }
        Berth {
            keel: middle + Vec3::Z * 0.9,
            turn: Quat::from_rotation_z(FRAC_PI_2) * Quat::from_rotation_y(-d.z.asin()),
            long,
        }
    }

    /// A beam between two points of a ship.
    fn beam(&mut self, a: Vec3, b: Vec3, thick: f32, tint: [f32; 3], lod: u8) {
        let d = b - a;
        let rot = Quat::from_rotation_arc(Vec3::X, d.normalize_or(Vec3::X));
        let half = Vec3::new(d.length() * 0.5 + thick * 0.4, thick, thick);
        self.put((a + b) * 0.5, rot, half, Shape::Box, WOOD, tint, lod);
    }

    /// Keel, stems and ribs, and planks up to a share of the height.
    fn frames(&mut self, s: Berth, planked: f32) {
        let (l, deep) = (s.long, s.long * 0.20);
        let at = |x: f32, y: f32, z: f32| s.at(Vec3::new(x * l * 0.5, y, z * deep));
        self.beam(at(-0.9, 0.0, 0.0), at(0.84, 0.0, 0.0), 0.36, FRESH, 6);
        self.beam(at(0.84, 0.0, 0.0), at(1.02, 0.0, 0.62), 0.34, FRESH, 6);
        self.beam(at(1.02, 0.0, 0.62), at(1.10, 0.0, 1.16), 0.32, FRESH, 6);
        self.beam(at(-0.9, 0.0, 0.0), at(-0.98, 0.0, 1.35), 0.34, FRESH, 6);
        let heights = [0.0f32, 0.12, 0.32, 0.62, 1.0];
        const RIBS: usize = 15;
        for i in 0..RIBS {
            let x = -0.88 + 1.74 * i as f32 / (RIBS - 1) as f32;
            for side in [-1.0f32, 1.0] {
                for h in heights.windows(2) {
                    let p = |up: f32| at(x, side * s.side(x, up), up);
                    self.beam(p(h[0]), p(h[1]), 0.17, FRESH, 7);
                }
            }
            if i % 2 == 0 {
                let w = s.side(x, 0.8);
                self.beam(at(x, -w, 0.8), at(x, w, 0.8), 0.14, FRESH, 9);
            }
        }
        // The rail that holds the ribs together, and the planks below it.
        let mut runs = vec![(0.98f32, 0.12f32)];
        let rows = (planked * 12.0) as usize;
        runs.extend((0..rows).map(|k| ((k as f32 + 0.6) / 12.0, deep * 0.05)));
        for (up, thick) in runs {
            const PARTS: usize = 12;
            for side in [-1.0f32, 1.0] {
                for i in 0..PARTS {
                    let x = |i: usize| -0.94 + 1.88 * i as f32 / PARTS as f32;
                    let p = |i: usize| at(x(i), side * (s.side(x(i), up) + 0.16), up);
                    let (a, b) = (p(i), p(i + 1));
                    let d = b - a;
                    let rot = Quat::from_rotation_arc(Vec3::X, d.normalize_or(Vec3::X));
                    let half = Vec3::new(d.length() * 0.5 + 0.06, 0.09, thick);
                    let tone = 0.9 + 0.2 * ((i * 7 + (up * 90.0) as usize) % 5) as f32 / 5.0;
                    let tint = FRESH.map(|c| c * tone);
                    self.put((a + b) * 0.5, rot, half, Shape::Box, WOOD, tint, 7);
                }
            }
        }
    }

    fn hull(&mut self, s: Berth) {
        let (l, deep) = (s.long, s.long * 0.105);
        let half = Vec3::new(l * 0.5, l * 0.135, deep);
        let at = s.at(Vec3::Z * deep * 0.98);
        self.put(at, s.turn, half, Shape::Hull, WOOD, [0.86, 0.62, 0.42], 5);
        for x in [0.2, -0.3] {
            // Feet of the masts to come.
            let p = s.at(Vec3::new(x * l, 0.0, deep * 1.9));
            let half = Vec3::new(l * 0.010, l * 0.010, 1.1);
            self.put(p, s.turn, half, Shape::Cylinder, WOOD, FRESH, 9);
        }
    }

    /// Props against the sides, and a scaffold to walk on.
    fn stage(&mut self, s: Berth, kind: usize) {
        let (l, deep) = (s.long, s.long * 0.20);
        for side in [-1.0f32, 1.0] {
            for i in 0..7 {
                let x = (i as f32 / 6.0 - 0.5) * 0.78;
                let top = s.at(Vec3::new(x * l, side * s.side(x * 2.0, 0.55), 0.55 * deep));
                let foot = top.truncate() + Vec2::new(-side * 3.4, 0.0);
                self.beam(top, foot.extend(self.z(foot) - 0.2), 0.12, GREY, 8);
            }
            if kind == 0 && side < 0.0 {
                continue;
            }
            // Two walks, one above the other, on poles.
            let out = l * 0.135 + 1.5;
            let n = 6;
            for i in 0..=n {
                let x = (i as f32 / n as f32 - 0.5) * 0.86 * l;
                for w in [0.0f32, 1.3] {
                    let p = s.at(Vec3::new(x, side * (out + w), 0.0)).truncate();
                    let z = self.z(p);
                    self.column(p, z - 0.5, z + 2.4 + deep, (0.09, 0.08), WOOD, GREY, 9);
                }
            }
            for up in [0.42, 0.95] {
                let end = |x: f32| s.at(Vec3::new(x * l, side * (out + 0.65), up * deep));
                let (a, b) = (end(-0.44), end(0.44));
                self.sloped(a, b, 0.72, 0.1, Shape::Box, WOOD, FRESH, 8);
            }
        }
    }

    /// A roof on posts where timber is sawn.
    fn shed(&mut self, c: Vec2) {
        let half = Vec2::new(17.0, 6.0);
        let z = self.z(c);
        for i in 0..5 {
            for side in [-1.0f32, 1.0] {
                let p = c + Vec2::new((i as f32 / 4.0 - 0.5) * 32.0, side * (half.y - 0.5));
                let foot = self.z(p) - 0.6;
                self.column(p, foot, z + 4.6, (0.26, 0.22), WOOD, GREY, 8);
            }
        }
        let lot = |half: Vec2| Lot { c, half, yaw: 0.0 };
        let slate = [0.52, 0.60, 0.66];
        let roof = lot(half + 0.8);
        let m = Material::StormRoof;
        self.block(roof, z + 4.5, z + 8.4, Shape::GableRoof, m, slate, 6);
        // A trestle with a trunk on it, half sawn.
        for x in [-7.0f32, 1.0, 9.0] {
            let p = c + Vec2::new(x, 0.0);
            let foot = Lot {
                c: p,
                half: Vec2::new(0.2, 1.2),
                yaw: 0.0,
            };
            let ground = self.z(p);
            self.block(foot, ground, ground + 1.1, Shape::Box, WOOD, GREY, 10);
        }
        let (a, b) = (c + Vec2::new(-10.0, 0.0), c + Vec2::new(12.0, 0.0));
        self.beam(a.extend(z + 1.5), b.extend(z + 1.5), 0.42, FRESH, 9);
    }

    /// Trunks, or planks with air between them.
    fn stack(&mut self, c: Vec2, k: usize) {
        let z = self.z(c);
        if k.is_multiple_of(2) {
            for row in 0..3usize {
                for i in 0..5 - row {
                    let x = (i as f32 - (4 - row) as f32 * 0.5) * 1.05;
                    let at = (c + Vec2::X * x).extend(z + 0.45 + 0.88 * row as f32);
                    let rot = Quat::from_rotation_x(FRAC_PI_2);
                    let half = Vec3::new(0.52, 0.46, 7.5 - 0.4 * row as f32);
                    self.put(at, rot, half, Shape::Cylinder, WOOD, [0.72, 0.62, 0.5], 9);
                }
            }
            return;
        }
        for row in 0..6 {
            let lot = Lot {
                c: c + Vec2::X * (row as f32 * 0.37).sin() * 0.2,
                half: Vec2::new(2.1, 5.4),
                yaw: 0.0,
            };
            let low = z + 0.2 + 0.42 * row as f32;
            self.block(lot, low, low + 0.26, Shape::Box, WOOD, FRESH, 9);
        }
    }

    /// Two tall poles tied at the top, with a third that holds them.
    fn shear_legs(&mut self, c: Vec2) {
        let top = c.extend(self.z(c) + 17.0);
        for (x, y) in [(-4.0, 1.5), (4.0, 1.5), (0.0, -8.0)] {
            let foot = c + Vec2::new(x, y);
            self.beam(foot.extend(self.z(foot) - 0.3), top, 0.2, GREY, 7);
        }
        self.beam(top, top - Vec3::Z * 11.0, 0.05, [0.8, 0.74, 0.6], 9);
        let load = top - Vec3::Z * 11.4;
        self.beam(load - Vec3::Y * 3.5, load + Vec3::Y * 3.5, 0.32, FRESH, 9);
    }
}
