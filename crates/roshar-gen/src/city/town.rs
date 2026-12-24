//! What every town has one of (`CivicKind`): the square with its cistern and stalls, a temple, the house of the
//! citylord, a domed hall, an Oathgate. `town_plan` says where they stand in towns without a plan of their own.

use super::parts::BRONZE;
use super::*;

const STONE: Material = Material::PaleLimestone;
const CREM: Material = Material::CremStone;
const WOOD: Material = Material::Timber;

/// The ground of a civic building, its front towards local -y.
pub(super) fn grounds(c: &Civic) -> Lot {
    Lot {
        c: c.pos,
        half: c.kind.half_m() * c.size,
        yaw: c.yaw + FRAC_PI_2,
    }
}

impl Builder<'_> {
    pub(super) fn civics(&mut self) {
        let city = self.city;
        for c in &city.plan.civics {
            let lot = grounds(c);
            match c.kind {
                CivicKind::Market => self.market(lot),
                CivicKind::Chapel => self.chapel(lot, c.size),
                CivicKind::Manor => self.manor(lot, c.size),
                CivicKind::Hall => self.domed_hall(lot, c.size),
                CivicKind::Oathgate => self.oathgate(lot),
            }
        }
    }

    /// Part of a building in the frame of its ground.
    fn part(&self, lot: &Lot, x: f32, y: f32, hx: f32, hy: f32) -> Lot {
        Lot {
            c: lot.c + Vec2::from_angle(lot.yaw).rotate(Vec2::new(x, y)),
            half: Vec2::new(hx, hy),
            yaw: lot.yaw,
        }
    }

    fn market(&mut self, lot: Lot) {
        let (c, r) = (lot.c, lot.half.x);
        let z = self.z(c);
        let tint = self.city.plan.style.wall_tint;
        // Rain from the storms is kept in a cistern under a roof.
        self.column(c, z - 1.2, z + 0.9, (4.2, 4.0), STONE, tint, 7);
        let water = [0.10, 0.52, 1.9];
        self.column(c, z, z + 0.95, (3.4, 3.4), Material::Bronze, water, 9);
        for k in 0..6 {
            let p = c + Vec2::from_angle(k as f32 / 6.0 * TAU) * 3.7;
            self.column(p, z, z + 4.2, (0.28, 0.24), STONE, tint, 9);
        }
        self.column(c, z + 4.2, z + 4.7, (4.9, 4.9), STONE, tint, 7);
        self.column(
            c,
            z + 4.7,
            z + 6.6,
            (4.5, 0.4),
            Material::StormRoof,
            tint,
            7,
        );
        for (ring, rr) in [r - 5.5, r - 14.0].into_iter().enumerate() {
            if rr < 9.0 {
                continue;
            }
            let n = (rr * TAU / 8.4) as usize;
            for k in 0..n {
                let mut dice = Dice::at(self.world, c + Vec2::new(k as f32, rr), 0x4C01);
                let a = (k as f32 + 0.5 * ring as f32) / n as f32 * TAU;
                let p = c + Vec2::from_angle(a) * rr;
                let on_way =
                    (self.city.plan.gates.iter()).any(|&g| segment_distance(p, c, g) < 5.5);
                if on_way || dice.unit() < 0.35 {
                    continue;
                }
                self.stall(p, a + FRAC_PI_2);
            }
        }
        for k in 0..6 {
            let a = (k as f32 + 0.5) / 6.0 * TAU;
            self.lamp(c + Vec2::from_angle(a) * 8.0, 3.6);
        }
    }

    /// A long low vault that turns its round end to the east, whatever way its door looks, and a squat tower.
    fn chapel(&mut self, lot: Lot, size: f32) {
        let (lo, hi) = self.span(&lot);
        let tint = self.city.plan.style.wall_tint;
        let pale = tint.map(|c| (c * 1.12).min(1.0));
        let s = size;
        let pad = self.part(&lot, 0.0, 0.0, 9.6 * s, 13.6 * s);
        let floor = hi + 0.5;
        self.block(pad, lo - 1.2, floor, Shape::Box, STONE, pale, 7);
        let nave = self.part(&lot, 0.0, 1.0 * s, 6.4 * s, 10.6 * s);
        let up = floor + 5.4 * s;
        self.block(nave, floor, up, Shape::Box, CREM, tint, 6);
        // Its roof is half a lying cylinder.
        let r = 6.7 * s;
        self.put(
            nave.c.extend(up - r * 0.25),
            Quat::from_rotation_z(nave.yaw) * Quat::from_rotation_x(FRAC_PI_2),
            Vec3::new(r, r, nave.half.y + 0.3),
            Shape::Cylinder,
            CREM,
            pale,
            6,
        );
        for side in [-1.0f32, 1.0] {
            for k in 0..4 {
                let y = (-6.6 + 5.0 * k as f32) * s;
                let rib = self.part(&lot, side * 7.0 * s, y, 1.1 * s, 0.55 * s);
                self.block(rib, lo - 0.6, up - 0.4, Shape::Box, STONE, pale, 8);
                let light = self.part(&lot, side * 6.45 * s, y + 2.5 * s, 0.08, 0.55 * s);
                let glow = Material::StormlightGlass;
                self.block(
                    light,
                    floor + 1.6,
                    up - 0.9,
                    Shape::Box,
                    glow,
                    [0.62, 0.56, 0.44],
                    9,
                );
            }
        }
        let tower = self.part(&lot, 0.0, -9.6 * s, 3.4 * s, 3.4 * s);
        let top = floor + 15.0 * s;
        self.block(tower, lo - 0.6, top, Shape::Box, CREM, tint, 6);
        let ledge = self.part(&lot, 0.0, -9.6 * s, 3.8 * s, 3.8 * s);
        self.block(ledge, top, top + 0.7, Shape::Box, STONE, pale, 7);
        for (x, y) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let post = self.part(&lot, x * 2.9 * s, (-9.6 + y * 2.9) * s, 0.4, 0.4);
            self.block(post, top + 0.7, top + 3.4, Shape::Box, STONE, pale, 8);
        }
        let bell = tower.c;
        self.column(
            bell,
            top + 1.1,
            top + 2.9,
            (1.3, 0.8),
            Material::Bronze,
            BRONZE,
            8,
        );
        self.block(
            ledge,
            top + 3.4,
            top + 6.2,
            Shape::HipRoof,
            Material::StormRoof,
            tint,
            6,
        );
        let door = self.part(&lot, 0.0, -13.05 * s, 1.3 * s, 0.15);
        self.block(
            door,
            floor - 0.3,
            floor + 3.2 * s,
            Shape::Box,
            WOOD,
            [0.5; 3],
            9,
        );
        for k in 0..3 {
            let step = self.part(&lot, 0.0, (-13.9 - 0.4 * k as f32) * s, 2.6 * s, 0.4);
            let z = floor - 0.17 * (k + 1) as f32;
            self.block(step, lo - 0.6, z, Shape::Box, STONE, pale, 10);
        }
    }

    /// Two wings and a main house around a court that is open to the front, behind a wall with a gate.
    fn manor(&mut self, lot: Lot, size: f32) {
        let (lo, hi) = self.span(&lot);
        let style = &self.city.plan.style;
        let (tint, roof, banner) = (style.houses[0], style.roofs[0], style.banner);
        let (front, s) = (style.front, size);
        let floor = hi + 0.4;
        let base = self.part(&lot, 0.0, 0.0, 22.0 * s, 18.0 * s);
        self.block(
            base,
            lo - 1.5,
            floor,
            Shape::Box,
            Material::FieldStone,
            tint,
            7,
        );
        let house = |b: &mut Self, x: f32, y: f32, hx: f32, hy: f32, storeys: f32| {
            let body = b.part(&lot, x * s, y * s, hx * s, hy * s);
            let top = floor + storeys * STOREY_M;
            b.block(body, floor - 0.4, top, Shape::Box, front, tint, 6);
            let cornice = Lot {
                half: body.half + 0.3,
                ..body
            };
            b.block(cornice, top, top + 0.4, Shape::Box, STONE, tint, 8);
            let (half, yaw) = match body.half.y > body.half.x {
                true => (body.half.yx(), body.yaw + FRAC_PI_2),
                false => (body.half, body.yaw),
            };
            let cover = Lot {
                half: half + 0.6,
                yaw,
                ..body
            };
            let up = top + 0.4 + half.y * 0.8;
            b.block(
                cover,
                top + 0.4,
                up,
                Shape::HipRoof,
                Material::StormRoof,
                roof,
                6,
            );
            top
        };
        let top = house(self, 0.0, 9.0, 13.0, 6.5, 3.0);
        for side in [-1.0f32, 1.0] {
            house(self, side * 16.0, 3.0, 5.0, 12.5, 2.0);
        }
        // Steps and a porch before the main door.
        for k in 0..2 {
            let step = self.part(&lot, 0.0, (1.2 - 0.9 * k as f32) * s, 4.0 * s, 1.3 * s);
            let z = floor + 0.5 - 0.25 * k as f32;
            self.block(step, floor - 0.3, z, Shape::Box, STONE, tint, 9);
        }
        let (a, b) = (
            self.part(&lot, -3.4 * s, 0.6 * s, 0.0, 0.0).c,
            self.part(&lot, 3.4 * s, 0.6 * s, 0.0, 0.0).c,
        );
        self.colonnade(a, b, floor + 0.4, floor + 4.6, 0.32, tint);
        let porch = self.part(&lot, 0.0, 1.5 * s, 4.4 * s, 1.5 * s);
        self.block(porch, floor + 5.1, floor + 5.6, Shape::Box, STONE, tint, 8);
        let wall =
            |b: &Self, x: f32, y: f32, hx: f32, hy: f32| b.part(&lot, x * s, y * s, hx * s, hy);
        for side in [-1.0f32, 1.0] {
            let w = wall(self, side * 12.6, -17.4, 9.4, 0.35);
            self.block(
                w,
                lo - 1.0,
                floor + 2.6,
                Shape::Box,
                Material::FieldStone,
                tint,
                8,
            );
            let post = self.part(&lot, side * 3.0 * s, -17.4 * s, 0.7, 0.7);
            self.block(post, lo - 1.0, floor + 3.6, Shape::Box, STONE, tint, 8);
            let flag = self.part(&lot, side * 6.0 * s, 2.35 * s, 0.7, 0.04);
            self.block(
                flag,
                top - 5.5,
                top - 0.6,
                Shape::Box,
                Material::Canvas,
                banner,
                9,
            );
            self.lamp(self.part(&lot, side * 5.0 * s, -4.0 * s, 0.0, 0.0).c, 3.2);
        }
    }

    fn domed_hall(&mut self, lot: Lot, size: f32) {
        let (lo, hi) = self.span(&lot);
        let style = &self.city.plan.style;
        let (tint, s) = (style.wall_tint, size);
        let pale = tint.map(|c| (c * 1.15).min(1.05));
        let (paint, front) = (style.houses[0], style.front);
        let floor = hi + 1.1;
        self.block(lot, lo - 1.5, floor, Shape::Box, STONE, pale, 6);
        for k in 0..5 {
            let y = -lot.half.y - 0.35 - 0.7 * k as f32;
            let step = self.part(&lot, 0.0, y, 6.0 * s, 0.36);
            let z = floor - 0.2 * (k + 1) as f32;
            self.block(step, lo - 1.5, z, Shape::Box, STONE, pale, 9);
        }
        let body = self.part(&lot, 0.0, 2.2 * s, 14.0 * s, 10.4 * s);
        let top = floor + 8.6 * s;
        self.block(body, floor, top, Shape::Box, front, paint, 5);
        let over = Lot {
            half: body.half + 0.7,
            ..body
        };
        self.block(over, top, top + 1.0, Shape::Box, STONE, pale, 6);
        // Pointed arches carry a roof over the front.
        const BAYS: i32 = 5;
        let wide = 28.0 * s / BAYS as f32;
        for k in 0..=BAYS {
            let x = (k as f32 - BAYS as f32 * 0.5) * wide;
            let p = self.part(&lot, x, -12.4 * s, 0.0, 0.0).c;
            self.column(p, floor, floor + 4.6 * s, (0.46, 0.40), STONE, pale, 8);
            if k < BAYS {
                let arch = self.part(&lot, x + wide * 0.5, -12.4 * s, wide * 0.5, 0.5);
                let z = floor + 4.6 * s;
                self.block(arch, z, z + wide * 0.5, Shape::Arch, STONE, pale, 8);
            }
        }
        let z = floor + 4.6 * s + wide * 0.5;
        let porch = self.part(&lot, 0.0, -10.6 * s, 14.4 * s, 2.5 * s);
        self.block(porch, z, z + 0.7, Shape::Box, STONE, pale, 7);
        let (c, r) = (body.c, 8.4 * s);
        self.column(c, top + 1.0, top + 4.2 * s, (r, r), STONE, pale, 5);
        for k in 0..12 {
            let a = (k as f32 + 0.5) / 12.0 * TAU;
            let window = Lot {
                c: c + Vec2::from_angle(a) * r,
                half: Vec2::new(0.6, 0.12),
                yaw: a + FRAC_PI_2,
            };
            let (z0, z1) = (top + 1.6, top + 3.6 * s);
            self.block(
                window,
                z0,
                z1,
                Shape::Box,
                Material::StormlightGlass,
                [0.5, 0.46, 0.38],
                9,
            );
        }
        self.column(
            c,
            top + 4.2 * s,
            top + 4.9 * s,
            (r * 1.06, r * 1.06),
            STONE,
            pale,
            6,
        );
        self.bulb(
            c,
            top + 4.9 * s,
            r * 0.98,
            r * 1.5,
            Material::Bronze,
            BRONZE,
            5,
        );
        for (x, y) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = self
                .part(&lot, x * 13.4 * s, (2.2 + y * 9.8) * s, 0.0, 0.0)
                .c;
            self.column(p, floor, top + 3.4 * s, (1.9 * s, 1.6 * s), STONE, pale, 6);
            self.bulb(
                p,
                top + 3.4 * s,
                1.8 * s,
                3.2 * s,
                Material::Bronze,
                BRONZE,
                7,
            );
        }
    }

    /// The round platform and its ring, on a paved place with ten posts, one for every city that has one.
    pub(super) fn oathgate(&mut self, lot: Lot) {
        let c = lot.c;
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for k in 0..12 {
            let z = self.z(c + Vec2::from_angle(k as f32 / 12.0 * TAU) * 26.0);
            (lo, hi) = (lo.min(z), hi.max(z));
        }
        let dark = Material::DarkAshlar;
        let top = hi + 2.8;
        self.column(
            c,
            lo - 1.0,
            top - 1.4,
            (28.4, 28.0),
            dark,
            [0.74, 0.75, 0.78],
            5,
        );
        self.column(c, top - 1.4, top, (26.2, 26.0), dark, [0.85, 0.86, 0.90], 5);
        let ring = Lot {
            c,
            half: Vec2::splat(22.5),
            yaw: 0.0,
        };
        let metal = Material::Bronze;
        self.block(
            ring,
            top - 0.7,
            top + 1.5,
            Shape::OathgateRing,
            metal,
            [1.06, 0.92, 0.72],
            5,
        );
        let light = [0.75, 0.95, 1.25];
        self.column(
            c,
            top + 0.8,
            top + 4.0,
            (1.8, 1.8),
            Material::StormlightGlass,
            light,
            9,
        );
        for k in 0..10 {
            let a = (k as f32 + 0.5) / 10.0 * TAU;
            let p = c + Vec2::from_angle(a) * 24.4;
            self.column(p, top, top + 3.6, (0.42, 0.30), dark, [0.9; 3], 9);
            self.column(p, top + 3.6, top + 4.2, (0.5, 0.2), metal, BRONZE, 9);
        }
        // Stairs on the side of the square.
        let front = Vec2::from_angle(lot.yaw - FRAC_PI_2);
        let n = ((top - lo) / 0.3).ceil() as i32;
        for k in 0..n {
            let step = Lot {
                c: c + front * (27.6 + 0.5 * k as f32),
                half: Vec2::new(4.5, 0.55),
                yaw: lot.yaw,
            };
            let z = top - 0.3 * (k + 1) as f32;
            self.block(step, lo - 1.0, z, Shape::Box, dark, [0.85; 3], 8);
        }
    }
}
