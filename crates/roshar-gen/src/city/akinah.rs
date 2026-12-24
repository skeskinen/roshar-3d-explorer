//! Akinah in ruins, on the ground of `akinah_ground`: the broken drum around the Oathgate, walls without roofs in rows
//! on the ten petals, broken towers at their ends, shells of dead greatshells on the beach, dark stacks of rock and
//! the ring of spikes in the sea that keeps ships away.

use super::*;
use crate::akinah_ground as flower;

const DARK: Material = Material::DarkAshlar;
const RUBBLE: Material = Material::FieldStone;
const SOOT: [f32; 3] = [1.16, 1.14, 1.10];
const CRUMBS: [f32; 3] = [0.62, 0.62, 0.60];
const PALE: [f32; 3] = [0.92, 0.90, 0.84];
const SHELL: [f32; 3] = [1.02, 0.98, 0.88];
/// The hall in the middle: its wall, the columns inside.
const DRUM_M: f32 = 58.0;
const COLUMNS_M: f32 = 41.0;
/// The spikes stand this far out, in two rows. The way in is to the south.
const SPIKES_M: f32 = 1_380.0;

impl Builder<'_> {
    pub(super) fn akinah(&mut self) {
        self.drum();
        for k in 0..flower::PETALS {
            self.petal(k);
        }
        self.fallen_rocks();
        self.shells();
        self.stacks();
        self.spikes();
    }

    /// A piece of a broken wall from `a` to `b`, each stretch as high as time has left it.
    pub(super) fn stump(
        &mut self,
        a: Vec2,
        b: Vec2,
        high: f32,
        thick: f32,
        look: (Material, [f32; 3]),
        lod: u8,
    ) {
        let n = (a.distance(b) / 2.3).ceil().max(1.0) as usize;
        let mut dice = Dice::at(self.world, a + b, 0xA201);
        let mut left = dice.range(0.35, 1.0);
        for i in 0..n {
            left = (left + dice.range(-0.24, 0.21)).clamp(0.05, 1.0);
            if left < 0.14 {
                continue;
            }
            let (p, q) = (
                a.lerp(b, i as f32 / n as f32),
                a.lerp(b, (i + 1) as f32 / n as f32),
            );
            let d = q - p;
            let lot = Lot {
                c: (p + q) * 0.5,
                half: Vec2::new(d.length() * 0.5 + 0.02, thick),
                yaw: d.to_angle(),
            };
            let (lo, hi) = self.span(&lot);
            let tone = dice.range(0.88, 1.08);
            let (stone, tint) = (look.0, look.1.map(|c| c * tone));
            self.block(
                lot,
                lo - 0.8,
                hi + high * left,
                Shape::Box,
                stone,
                tint,
                lod,
            );
        }
    }

    fn boulder(&mut self, p: Vec2, r: f32, dice: &mut Dice, tint: [f32; 3], lod: u8) {
        let half = Vec3::new(r, r * dice.range(0.6, 0.95), r * dice.range(0.45, 0.8));
        let turn = Quat::from_rotation_z(dice.range(0.0, TAU));
        let z = self.z(p) + half.z * 0.35;
        self.put(p.extend(z), turn, half, Shape::Rock, RUBBLE, tint, lod);
    }

    fn drum(&mut self) {
        let z = self.z(Vec2::ZERO);
        // Three round steps, worn.
        for (r, up) in [(74.0, 0.5), (70.0, 1.1), (66.0, 1.7)] {
            self.column(Vec2::ZERO, z - 2.0, z + up, (r, r - 0.5), DARK, SOOT, 6);
        }
        let floor = z + 1.7;
        const PIERS: usize = 40;
        for i in 0..PIERS {
            let a = i as f32 / PIERS as f32 * TAU;
            let mut dice = Dice::at(self.world, Vec2::from_angle(a) * DRUM_M, 0xA202);
            // It fell towards the west, away from the storms.
            let left = 0.62 + 0.38 * (a - 0.35).cos() + dice.range(-0.12, 0.10);
            let top = floor + 34.0 * left.clamp(0.10, 1.0);
            let wide = DRUM_M * TAU / PIERS as f32;
            let pier = |half: Vec2, r: f32| Lot {
                c: Vec2::from_angle(a) * r,
                half,
                yaw: a + FRAC_PI_2,
            };
            let foot = pier(Vec2::new(1.7, 2.3), DRUM_M);
            self.block(foot, floor - 1.0, top, Shape::Box, DARK, SOOT, 5);
            let rib = pier(Vec2::new(0.8, 0.8), DRUM_M + 2.9);
            self.block(
                rib,
                floor - 1.0,
                top - 4.0,
                Shape::Box,
                DARK,
                PALE.map(|c| c * 1.7),
                7,
            );
            // Arches from pier to pier in two rows, where both still stand.
            let next = Lot {
                c: Vec2::from_angle(a + TAU * 0.5 / PIERS as f32) * DRUM_M,
                half: Vec2::new(wide * 0.5 - 1.2, 1.5),
                yaw: a + FRAC_PI_2 + TAU * 0.5 / PIERS as f32,
            };
            for row in 0..2 {
                let spring = floor + 7.0 + 13.0 * row as f32;
                if top > spring + 6.5 {
                    self.block(next, spring, spring + 4.4, Shape::Arch, DARK, SOOT, 6);
                    self.block(next, spring + 4.3, spring + 6.2, Shape::Box, DARK, SOOT, 6);
                }
            }
            if i % 2 == 0 {
                let p = Vec2::from_angle(a + 0.05) * COLUMNS_M;
                let up = floor + 21.0 * (left * dice.range(0.3, 1.0)).clamp(0.08, 1.0);
                self.column(p, floor, up, (1.7, 1.5), DARK, PALE.map(|c| c * 1.8), 7);
                self.column(p, floor, floor + 1.1, (2.4, 2.2), DARK, SOOT, 9);
            }
        }
        // The Oathgate, half under crem.
        self.column(
            Vec2::ZERO,
            floor - 1.0,
            floor + 1.3,
            (27.0, 26.0),
            DARK,
            [0.5; 3],
            6,
        );
        let ring = Lot {
            c: Vec2::ZERO,
            half: Vec2::splat(22.5),
            yaw: 0.0,
        };
        let old = [0.55, 0.66, 0.55];
        self.block(
            ring,
            floor + 0.6,
            floor + 2.5,
            Shape::OathgateRing,
            Material::Bronze,
            old,
            6,
        );
        let mut dice = Dice(0xA203);
        for _ in 0..26 {
            let p = Vec2::from_angle(dice.unit() * TAU) * dice.range(14.0, 56.0);
            let r = dice.range(0.8, 3.4);
            let half = Vec3::new(r, r * 0.8, r * dice.range(0.35, 0.7));
            let turn = Quat::from_rotation_z(dice.range(0.0, TAU));
            let at = p.extend(floor + half.z * 0.3);
            self.put(at, turn, half, Shape::Rock, RUBBLE, CRUMBS, 8);
        }
        // Long pieces of the dome lie where they fell.
        for i in 0..9 {
            let a = 2.2 + i as f32 * 0.24;
            let p = Vec2::from_angle(a) * dice.range(66.0, 96.0);
            let half = Vec3::new(dice.range(5.0, 9.0), dice.range(2.5, 4.0), 0.9);
            let turn = Quat::from_rotation_z(dice.range(0.0, TAU))
                * Quat::from_rotation_y(dice.range(-0.35, 0.35))
                * Quat::from_rotation_x(dice.range(-0.4, 0.4));
            let at = p.extend(self.z(p) + 0.9);
            self.put(at, turn, half, Shape::Box, DARK, SOOT, 7);
        }
    }

    fn petal(&mut self, k: usize) {
        let x = flower::axis(k);
        let place = |r: f32, side: f32| x * r + x.perp() * side;
        let mut dice = Dice(hash2(0xA204, k as i64, 0));
        // Pillars along both edges.
        for side in [-1.0f32, 1.0] {
            let mut r = flower::INNER_M + 14.0;
            while r < flower::OUTER_M - 34.0 {
                let p = place(r, side * (flower::half_width(r) - 7.5));
                let left = dice.unit();
                if left > 0.22 {
                    let z = self.z(p);
                    let up = 1.2 + 8.6 * left * left;
                    self.column(
                        p,
                        z - 1.0,
                        z + up,
                        (1.15, 0.98),
                        DARK,
                        SOOT.map(|c| c * 1.15),
                        8,
                    );
                    if left > 0.9 {
                        self.column(p, z + up, z + up + 0.8, (1.2, 1.7), DARK, SOOT, 9);
                    } else if left < 0.5 {
                        // The rest of it beside the stump.
                        let a = dice.range(0.0, TAU);
                        let q = p + Vec2::from_angle(a) * 5.0;
                        let turn = Quat::from_rotation_z(a) * Quat::from_rotation_y(FRAC_PI_2);
                        let half = Vec3::new(1.0, 1.0, 3.2);
                        let at = q.extend(self.z(q) + 0.75);
                        self.put(at, turn, half, Shape::Cylinder, DARK, SOOT, 9);
                    }
                }
                r += 13.0;
            }
        }
        // Rows of halls and houses across the petal, with ways between them.
        let mut r = flower::INNER_M + 48.0;
        while r < flower::OUTER_M - 60.0 {
            let deep = dice.range(15.0, 22.0);
            let wide = flower::half_width(r).min(flower::half_width(r + deep)) - 15.0;
            for side in [-1.0f32, 1.0] {
                let mut s = 4.5;
                while s + 9.0 < wide {
                    let w = dice.range(10.0, 19.0).min(wide - s);
                    let rooms = [
                        place(r, side * s),
                        place(r + deep, side * s),
                        place(r + deep, side * (s + w)),
                        place(r, side * (s + w)),
                    ];
                    let high = dice.range(3.2, 8.5);
                    for i in 0..4 {
                        if dice.unit() < 0.86 {
                            self.stump(rooms[i], rooms[(i + 1) % 4], high, 0.55, (DARK, SOOT), 8);
                        }
                    }
                    if dice.unit() < 0.5 {
                        let t = dice.range(0.35, 0.65);
                        let (a, b) = (rooms[0].lerp(rooms[1], t), rooms[3].lerp(rooms[2], t));
                        self.stump(a, b, high * 0.8, 0.42, (DARK, SOOT), 9);
                    }
                    for _ in 0..3 {
                        let p = place(r + deep * dice.unit(), side * (s + w * dice.unit()));
                        let size = dice.range(0.5, 1.9);
                        self.boulder(p, size, &mut dice, CRUMBS, 10);
                    }
                    s += w + if dice.unit() < 0.3 { 5.0 } else { 0.0 };
                }
            }
            r += deep + dice.range(6.0, 9.5);
        }
        // A tower at the end, broken off.
        let c = place(flower::OUTER_M - 38.0, 0.0);
        let z = self.z(c);
        let high = dice.range(9.0, 34.0);
        self.broken_tower(c, 9.2, high, (DARK, SOOT), &mut dice);
        self.column(c, z - 2.0, z + 0.9, (12.5, 12.0), DARK, SOOT, 7);
    }

    /// The highest side of it stands somewhere, the rest is lower.
    pub(super) fn broken_tower(
        &mut self,
        c: Vec2,
        r: f32,
        high: f32,
        look: (Material, [f32; 3]),
        dice: &mut Dice,
    ) {
        let z = self.z(c);
        let lean = dice.range(0.0, TAU);
        const SIDES: usize = 16;
        for i in 0..SIDES {
            let a = i as f32 / SIDES as f32 * TAU;
            let lot = Lot {
                c: c + Vec2::from_angle(a) * r,
                half: Vec2::new(r * 0.212, 1.0),
                yaw: a + FRAC_PI_2,
            };
            let share = (0.55 + 0.45 * (a - lean).cos() + dice.range(-0.12, 0.1)).max(0.08);
            self.block(
                lot,
                z - 2.0,
                z + high * share,
                Shape::Box,
                look.0,
                look.1,
                6,
            );
        }
    }

    fn fallen_rocks(&mut self) {
        let mut dice = Dice(0xA205);
        for _ in 0..520 {
            let p = Vec2::from_angle(dice.unit() * TAU) * dice.range(78.0, 560.0);
            let off = flower::edge(p);
            if !(0.5..15.0).contains(&off) {
                continue;
            }
            // Most lies at the foot of the petals.
            let r = dice.range(0.4, 2.8) * (1.3 - off / 15.0);
            self.boulder(
                p,
                r,
                &mut dice,
                SOOT.map(|c| c * 1.05),
                if r > 1.4 { 8 } else { 10 },
            );
        }
    }

    /// Of great beasts that died on the beach, only shells are left.
    fn shells(&mut self) {
        let mut dice = Dice(0xA206);
        let mut left = 26;
        for _ in 0..600 {
            let a = dice.unit() * TAU;
            let p = Vec2::from_angle(a) * dice.range(590.0, 850.0);
            let z = self.z(p);
            if left == 0 || !(0.6..4.2).contains(&z) {
                continue;
            }
            left -= 1;
            let s = dice.range(0.7, 1.9);
            let yaw = dice.range(0.0, TAU);
            let (x, y) = (Vec2::from_angle(yaw), Vec2::from_angle(yaw).perp());
            // Plates of the back, one behind the other and smaller to both ends.
            for i in 0..7 {
                let t = i as f32 / 3.0 - 1.0;
                let q = p + x * t * 9.5 * s;
                let swell = (1.0 - 0.62 * t * t) * s;
                let half = Vec3::new(2.1 * s, 4.6 * swell, 3.0 * swell);
                let turn = Quat::from_rotation_z(yaw)
                    * Quat::from_rotation_y(0.16 * t + dice.range(-0.05, 0.05));
                let at = q.extend(self.z(q) - 0.25);
                self.put(at, turn, half, Shape::Rock, RUBBLE, SHELL, 7);
                if i % 2 == 0 {
                    for side in [-1.0f32, 1.0] {
                        // Hollow legs, bent.
                        let foot = q + y * side * 7.0 * swell;
                        let from = (q + y * side * 3.6 * swell).extend(at.z + 1.7 * swell);
                        let to = foot.extend(self.z(foot) + 0.2);
                        let knee = (from + to) * 0.5 + Vec3::Z * 1.9 * swell;
                        for (u, v) in [(from, knee), (knee, to)] {
                            self.sloped(u, v, 0.34 * s, 0.6 * s, Shape::Box, RUBBLE, SHELL, 9);
                        }
                    }
                }
            }
        }
    }

    /// Dark towers of natural rock behind the city.
    fn stacks(&mut self) {
        let mut dice = Dice(0xA207);
        for _ in 0..34 {
            // None where ships come in.
            let a = dice.range(-0.2, 3.35);
            let c = Vec2::from_angle(a) * dice.range(585.0, 800.0);
            let tall = dice.range(16.0, 58.0);
            for i in 0..3 {
                let p = c + Vec2::from_angle(dice.unit() * TAU) * 9.0 * i as f32;
                let r = dice.range(6.0, 11.0) * (1.0 - 0.2 * i as f32);
                let high = tall * (1.0 - 0.3 * i as f32);
                let half = Vec3::new(r, r * dice.range(0.65, 1.0), high * 0.62);
                let turn = Quat::from_rotation_z(dice.range(0.0, TAU))
                    * Quat::from_rotation_x(dice.range(-0.07, 0.07));
                let at = p.extend(self.z(p).max(-6.0) + high * 0.3);
                self.put(at, turn, half, Shape::Rock, RUBBLE, [0.20, 0.20, 0.22], 5);
            }
        }
    }

    fn spikes(&mut self) {
        const N: usize = 150;
        for row in 0..2 {
            for i in 0..N {
                let mut dice = Dice(hash2(0xA208, row, i as i64));
                let a = (i as f32 + 0.5 * row as f32 + dice.range(-0.2, 0.2)) / N as f32 * TAU;
                let p =
                    Vec2::from_angle(a) * (SPIKES_M + 46.0 * row as f32 + dice.range(-9.0, 9.0));
                // Broken off on both sides of the way in.
                let off = (a - TAU * 0.75).abs();
                if off < 0.035 {
                    continue;
                }
                let high = if off < 0.12 {
                    dice.range(0.6, 3.0)
                } else {
                    dice.range(14.0, 27.0)
                };
                let bed = self.z(p).min(-2.0) - 1.0;
                let lean = Vec2::from_angle(a) * dice.range(0.05, 0.30)
                    + Vec2::from_angle(a).perp() * dice.range(-0.08, 0.08);
                let turn = Quat::from_rotation_arc(Vec3::Z, lean.extend(1.0).normalize());
                let long = (high - bed) * 0.5;
                let r = dice.range(3.0, 4.6);
                // Two pieces: thick to above the water, then a point.
                let low = p.extend(bed + long * 0.55);
                let tint = [0.46, 0.46, 0.50];
                self.taper(low, turn, r, r * 0.68, long * 0.55, tint, 5);
                let tip = low + turn * Vec3::Z * long * 0.998;
                let blunt = if off < 0.12 { 0.6 } else { 0.04 };
                self.taper(tip, turn, r * 0.68, r * blunt, long * 0.45, tint, 5);
            }
        }
    }

    /// A leaning cone, `at` its middle, cut off at the radius `r1`.
    #[allow(clippy::too_many_arguments)]
    fn taper(
        &mut self,
        at: Vec3,
        turn: Quat,
        r0: f32,
        r1: f32,
        half_long: f32,
        tint: [f32; 3],
        lod: u8,
    ) {
        let half = Vec3::new(r0, r1, half_long);
        self.put(at, turn, half, Shape::Cylinder, RUBBLE, tint, lod);
    }
}
