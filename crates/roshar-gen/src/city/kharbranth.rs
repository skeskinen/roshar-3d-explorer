//! Kharbranth: painted houses in rows on the terraces of its cleft, streets of stairs, bell towers, the
//! harbour, and the Conclave with its pillars and bronze domes at the top.

use super::parts::{BRONZE, Tint};
use super::*;
use crate::kharbranth_ground::*;

/// The street on a terrace lies at its brink, the houses stand against the rock behind.
const STREET_M: f32 = 4.7;
const HOUSE_M: f32 = 9.8;
const WHITE: Tint = [0.97, 0.95, 0.91];
const LIGHT: Tint = [1.0, 0.78, 0.44];
/// The three towers of the Conclave: place across, half width.
const WINGS: [(f32, f32); 3] = [(-66.0, 19.0), (0.0, 29.0), (66.0, 19.0)];

/// Where streets of stairs go up, as shares of the half width.
const STAIRS: [f32; 7] = [-0.82, -0.52, -0.25, 0.04, 0.3, 0.56, 0.84];
const STAIR_HALF_M: f32 = 1.7;

/// A lot at `(u, t)`, facing the harbour.
fn facing(u: f32, t: f32, half: Vec2) -> Lot {
    let x = place(u, t + 0.5) - place(u, t - 0.5);
    Lot {
        c: place(u, t),
        half,
        yaw: x.y.atan2(x.x),
    }
}

fn stair_at(k: usize, i: usize) -> f32 {
    STAIRS[i] * half_width(FOOT_U + k as f32 * DEPTH_M)
}

impl Builder<'_> {
    pub(super) fn kharbranth(&mut self) {
        for k in 0..TERRACES {
            self.row_of_houses(k);
            for i in 0..STAIRS.len() {
                // Not every street goes all the way.
                let mut dice = Dice::at(self.world, Vec2::new(k as f32, i as f32), 0x4B81);
                if k > 0 && dice.unit() < 0.12 {
                    continue;
                }
                self.street_of_stairs(k, i);
            }
        }
        self.cliff_houses();
        self.bell_towers();
        self.harbour();
        self.conclave();
        for i in 0..BENDS - 1 {
            let (a, b) = (bend(i), bend(i + 1));
            let n = (a.distance(b) / 34.0) as usize;
            for j in 1..n {
                let q = a.lerp(b, j as f32 / n as f32);
                self.lamp(place(q.x + ROAD_HALF_M + 0.4, q.y), 3.4);
            }
        }
    }

    fn row_of_houses(&mut self, k: usize) {
        let front = FOOT_U + k as f32 * DEPTH_M + STREET_M;
        let wide = half_width(front + 5.0) - 5.0;
        let mut t = -wide;
        while t < wide - 4.0 {
            let mut dice = Dice::at(self.world, Vec2::new(k as f32, t), 0x4B82);
            let size = dice.range(6.2, 11.6);
            let depth = HOUSE_M - dice.range(0.0, 1.6);
            let mid = t + size * 0.5;
            t += size + if dice.unit() < 0.1 { 2.4 } else { 0.0 };
            // Backs against the rock.
            let u = front + HOUSE_M - depth * 0.5;
            let half = Vec2::new(size, depth) * 0.5;
            let stairs = (0..STAIRS.len())
                .any(|i| (stair_at(k, i) - mid).abs() < half.x + STAIR_HALF_M + 0.2);
            let near_road = [-1.0f32, 0.0, 1.0].iter().any(|x| {
                [-1.0f32, 1.0]
                    .iter()
                    .any(|y| road(u + half.y * y, mid + half.x * x).0 < ROAD_HALF_M + 1.4)
            });
            if stairs || near_road || mid + half.x > wide {
                continue;
            }
            let lot = facing(u, mid, half);
            let (lo, hi) = self.span(&lot);
            if hi - lo > STOREY_M || !self.free(&lot) {
                continue;
            }
            let storeys = 1 + which(self.city.plan.style.storeys, dice.unit()) as u32;
            self.painted(lot, storeys, &mut dice);
        }
    }

    /// A house in the colour of its street corner: neighbours like to agree.
    fn painted(&mut self, lot: Lot, storeys: u32, dice: &mut Dice) {
        let houses = &self.city.plan.style.houses;
        let at = (self.city.plan.center + lot.c.as_dvec2()) / 95.0;
        let n = crate::noise::grad_noise2(self.world.seed ^ 0x4B83, at) * 0.9 + 0.5;
        let own = dice.unit() < 0.3;
        let i = if own { dice.unit() } else { n.rem_euclid(1.0) };
        self.paint = Some(houses[(i * houses.len() as f32) as usize % houses.len()]);
        self.house(lot, storeys, dice);
        self.paint = None;
        // Bells hang at every door.
        let (lo, hi) = self.span(&lot);
        let y = Vec2::from_angle(lot.yaw).perp();
        let x = Vec2::from_angle(lot.yaw) * dice.range(-0.5, 0.5) * lot.half.x;
        let c = lot.c + x - y * (lot.half.y + 0.35);
        self.bell(c, lo + (hi - lo) * 0.6 + 2.75, 0.2, 11);
    }

    /// Hangs from `z`.
    fn bell(&mut self, p: Vec2, z: f32, r: f32, lod: u8) {
        let m = Material::Bronze;
        self.column(p, z - r * 1.9, z - r * 0.5, (r, r * 0.62), m, BRONZE, lod);
        self.column(p, z - r * 0.5, z, (r * 0.5, r * 0.12), m, BRONZE, lod);
    }

    /// Steps up from terrace `k`, between the houses.
    fn street_of_stairs(&mut self, k: usize, i: usize) {
        const TREADS: usize = 16;
        let t = stair_at(k, i);
        let (from, to) = (
            FOOT_U + k as f32 * DEPTH_M + STREET_M - 0.4,
            FOOT_U + (k + 1) as f32 * DEPTH_M + 0.4,
        );
        if (0..5).any(|j| {
            let u = from + (to - from) * j as f32 / 4.0;
            road(u, t).0 < ROAD_HALF_M + 2.0
        }) {
            return;
        }
        let (a, b) = (place(from, t), place(to, t));
        let (low, high) = (self.z(a), self.z(b));
        let stone = [0.86, 0.83, 0.78];
        let m = Material::PaleLimestone;
        let body = |p: Vec2, z: f32| p.extend(z - 0.36);
        self.sloped(
            body(a, low),
            body(b, high),
            STAIR_HALF_M,
            3.0,
            Shape::Box,
            m,
            stone,
            8,
        );
        let d = b - a;
        for j in 0..TREADS {
            let tread = Lot {
                c: a + d * (j as f32 + 0.5) / TREADS as f32,
                half: Vec2::new(d.length() / TREADS as f32 * 0.5, STAIR_HALF_M + 0.05),
                yaw: d.y.atan2(d.x),
            };
            let top = low + (high - low) * (j + 1) as f32 / TREADS as f32;
            self.block(tread, top - 0.7, top, Shape::Box, m, stone, 10);
        }
    }

    /// Houses that cling to the shoulder of the cliffs, over the city.
    fn cliff_houses(&mut self) {
        for side in [-1.0f32, 1.0] {
            let mut u = QUAY_U + 30.0;
            while u < TOP_U + 40.0 {
                let mut dice = Dice::at(self.world, Vec2::new(u, side), 0x4B84);
                let size = dice.range(6.5, 11.0);
                u += size + if dice.unit() < 0.25 { 9.0 } else { 0.3 };
                // The flattest place across the shoulder.
                let lot = |off: f32| {
                    let t = side * (half_width(u) + off);
                    let along = place(u + 1.0, side * (half_width(u + 1.0) + off))
                        - place(u - 1.0, side * (half_width(u - 1.0) + off));
                    Lot {
                        c: place(u, t),
                        half: Vec2::new(size, 7.4) * 0.5,
                        yaw: along.y.atan2(along.x) + if side > 0.0 { TAU * 0.5 } else { 0.0 },
                    }
                };
                let best = (0..24)
                    .map(|i| lot(18.0 + i as f32 * 2.0))
                    .map(|l| {
                        let (lo, hi) = self.span(&l);
                        (hi - lo, l)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .unwrap();
                if best.0 < STOREY_M * 1.7 && dice.unit() < 0.8 {
                    self.painted(best.1, 1 + (dice.unit() * 2.4) as u32, &mut dice);
                }
            }
        }
    }

    fn bell_towers(&mut self) {
        for k in (2..TERRACES).step_by(3) {
            for side in [-1.0f32, 1.0] {
                let mut dice = Dice::at(self.world, Vec2::new(k as f32, side), 0x4B85);
                let u = FOOT_U + k as f32 * DEPTH_M + 2.6;
                let t = side * dice.range(0.12, 0.92) * half_width(u);
                if road(u, t).0 < ROAD_HALF_M + 4.0 {
                    continue;
                }
                let tall = dice.range(19.0, 31.0);
                self.bell_tower(place(u, t), 2.3, tall);
            }
        }
    }

    /// An open belfry on a slender shaft, under a bronze dome.
    fn bell_tower(&mut self, p: Vec2, r: f32, tall: f32) {
        let z = self.z(p);
        let m = Material::PaleLimestone;
        let top = z + tall;
        self.column(p, z - 3.0, z + 1.6, (r * 1.25, r * 1.2), m, WHITE, 8);
        self.column(p, z + 1.6, top, (r, r * 0.86), m, WHITE, 6);
        self.column(p, top, top + 0.5, (r * 1.18, r * 1.18), m, WHITE, 8);
        let high = r * 1.9;
        for i in 0..6 {
            let on = Vec2::from_angle(i as f32 / 6.0 * TAU) * r * 0.92;
            self.column(p + on, top + 0.5, top + high, (0.24, 0.2), m, WHITE, 9);
        }
        self.bell(p, top + high - 0.2, r * 0.5, 9);
        self.column(
            p,
            top + high,
            top + high + 0.5,
            (r * 1.15, r * 1.15),
            m,
            WHITE,
            8,
        );
        self.bulb(
            p,
            top + high + 0.4,
            r * 1.05,
            r * 1.9,
            Material::Bronze,
            BRONZE,
            6,
        );
    }

    /// Quay wall, sheds, jetties, cranes, and a light on either side.
    fn harbour(&mut self) {
        let stone = [0.80, 0.77, 0.72];
        let wide = half_width(QUAY_U) - 6.0;
        let n = (wide / 8.0) as i32;
        let piece = wide / n as f32;
        for i in -n..n {
            let t = (i as f32 + 0.5) * piece;
            let wall = facing(QUAY_U - 2.6, t, Vec2::new(piece * 0.505, 3.2));
            self.block(
                wall,
                -11.5,
                QUAY_Z + 0.15,
                Shape::Box,
                Material::DarkAshlar,
                stone,
                6,
            );
            if i % 2 == 0 {
                let p = place(QUAY_U - 4.6, t);
                let iron = [0.42, 0.40, 0.40];
                let z = QUAY_Z + 0.15;
                self.column(p, z, z + 0.7, (0.3, 0.36), Material::Bronze, iron, 11);
            }
        }
        // Sheds and inns between the quay and the first terrace.
        let mut t = -wide + 26.0;
        while t < wide - 26.0 {
            let mut dice = Dice::at(self.world, Vec2::new(t, 9.0), 0x4B86);
            let size = dice.range(11.0, 19.0);
            let mid = t + size * 0.5;
            t += size + dice.range(1.5, 9.0);
            let lot = facing(FOOT_U - 12.5, mid, Vec2::new(size * 0.5, 5.4));
            if road(FOOT_U - 12.5, mid).0 < size * 0.5 + ROAD_HALF_M + 5.0 {
                continue;
            }
            self.painted(lot, 2 + (dice.unit() < 0.35) as u32, &mut dice);
        }
        for i in 0..7 {
            let t = (i as f32 - 3.0) * 74.0;
            let long = [84.0, 112.0, 96.0, 128.0, 104.0, 118.0, 80.0][i];
            let pier = Strip {
                from: place(QUAY_U - 4.0, t),
                to: place(QUAY_U - 4.0, t) - (place(0.0, 0.0) - place(-1.0, 0.0)) * long,
                half_m: 3.2,
            };
            self.pier(&pier);
            self.crane(place(QUAY_U + 4.0, t + 12.0));
        }
        for side in [-1.0f32, 1.0] {
            // On a mole of boulders before the cliff.
            let p = place(QUAY_U - 46.0, side * (wide - 22.0));
            let m = Material::DarkAshlar;
            self.column(p, -13.0, 4.6, (15.0, 11.5), m, stone, 5);
            let root = place(QUAY_U - 2.0, side * (wide - 14.0));
            let d = p - root;
            let mole = Lot {
                c: (p + root) * 0.5,
                half: Vec2::new(d.length() * 0.5, 4.2),
                yaw: d.y.atan2(d.x),
            };
            self.block(mole, -13.0, 4.1, Shape::Box, m, stone, 6);
            let m = Material::PaleLimestone;
            self.column(p, 4.6, 9.0, (5.6, 5.2), m, WHITE, 6);
            self.column(p, 9.0, 34.0, (4.2, 3.0), m, WHITE, 4);
            self.column(p, 34.0, 35.0, (4.4, 4.4), m, WHITE, 6);
            let glass = Material::StormlightGlass;
            self.column(p, 35.0, 38.6, (1.9, 1.9), glass, LIGHT, 5);
            for i in 0..8 {
                let on = Vec2::from_angle(i as f32 / 8.0 * TAU) * 3.1;
                self.column(p + on, 35.0, 38.6, (0.26, 0.22), m, WHITE, 8);
            }
            self.column(p, 38.6, 39.2, (3.8, 3.8), m, WHITE, 6);
            self.bulb(p, 39.1, 3.5, 5.6, Material::Bronze, BRONZE, 5);
        }
    }

    fn crane(&mut self, p: Vec2) {
        let z = self.z(p);
        let wood = Material::Timber;
        let out = (place(-1.0, 0.0) - place(0.0, 0.0)).normalize();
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

    /// Carved into the cliff at the top: tiers of pillars, broad stairs, and squat domes of bronze.
    fn conclave(&mut self) {
        let court = terrace_z(TERRACES);
        let m = Material::PaleLimestone;
        let front = TOP_U + 108.0;
        let shade: Tint = [0.80, 0.77, 0.73];
        // Tier: how far back its front stands, half width, foot and top over the court.
        for (back, half, z0, z1) in [
            (0.0, 104.0, 0.0, 19.0),
            (13.0, 84.0, 19.0, 35.0),
            (26.0, 60.0, 35.0, 49.0),
        ] {
            let u = front + back;
            let (z0, z1) = (court + z0, court + z1);
            let deep = 46.0 - back * 0.5;
            // The wall stands behind the pillars.
            let hall = facing(u + 6.0 + deep * 0.5, 0.0, Vec2::new(half - 2.0, deep * 0.5));
            self.block(hall, z0 - 4.0, z1, Shape::Box, Material::Cloister, WHITE, 4);
            let floor = facing(u + 4.0, 0.0, Vec2::new(half + 0.6, 6.0));
            self.block(floor, z0 - 4.0, z0 + 0.7, Shape::Box, m, WHITE, 6);
            let roof = facing(
                u + deep * 0.5 + 1.4,
                0.0,
                Vec2::new(half + 1.0, deep * 0.5 + 3.4),
            );
            self.block(roof, z1 - 2.6, z1, Shape::Box, m, WHITE, 4);
            let cornice = facing(u - 1.2, 0.0, Vec2::new(half + 1.8, 1.4));
            self.block(cornice, z1 - 0.9, z1 + 0.2, Shape::Box, m, shade, 7);
            let n = (half / 4.4) as i32;
            for i in -n..=n {
                let t = i as f32 / n as f32 * (half - 1.8);
                // Room for the portal.
                if back == 0.0 && t.abs() < 7.5 {
                    continue;
                }
                let p = place(u, t);
                let r = if back == 0.0 { 1.25 } else { 1.0 };
                self.column(p, z0 + 0.6, z0 + 1.6, (r * 1.45, r * 1.3), m, WHITE, 9);
                self.column(p, z0 + 1.6, z1 - 3.4, (r, r * 0.84), m, WHITE, 6);
                self.column(p, z1 - 3.4, z1 - 2.5, (r * 0.9, r * 1.4), m, WHITE, 9);
            }
            // A railing on the roof before the next tier.
            let k = (half / 5.0) as i32;
            for i in -k..k {
                let t = (i as f32 + 0.5) * half / k as f32;
                let rail = facing(u - 1.6, t, Vec2::new(half / k as f32 * 0.5, 0.2));
                self.block(rail, z1 + 0.1, z1 + 1.2, Shape::Balustrade, m, WHITE, 9);
            }
        }
        for (t, r) in WINGS {
            let u = front + 34.0;
            let p = place(u, t);
            let foot = court + if t == 0.0 { 49.0 } else { 35.0 };
            self.column(p, foot - 8.0, foot + 4.6, (r, r * 0.98), m, WHITE, 4);
            self.column(p, foot + 4.6, foot + 5.6, (r * 1.05, r * 1.05), m, shade, 6);
            let lot = Lot {
                c: p,
                half: Vec2::splat(r * 0.97),
                yaw: 0.0,
            };
            let top = foot + 5.6 + r * 0.72;
            self.block(
                lot,
                foot + 5.5,
                top,
                Shape::Cupola,
                Material::Bronze,
                BRONZE,
                4,
            );
            self.column(
                p,
                top - 0.3,
                top + 3.6,
                (0.4, 0.08),
                Material::Bronze,
                BRONZE,
                7,
            );
        }
        // The portal, with the dark of the halls behind it.
        let dark = facing(front + 5.6, 0.0, Vec2::new(5.2, 0.6));
        let night = [0.10, 0.09, 0.09];
        self.block(
            dark,
            court,
            court + 11.4,
            Shape::Box,
            Material::Timber,
            night,
            7,
        );
        for side in [-1.0f32, 1.0] {
            let jamb = facing(front + 4.4, side * 6.2, Vec2::new(1.1, 1.8));
            self.block(jamb, court, court + 12.4, Shape::Box, m, WHITE, 7);
        }
        let lintel = facing(front + 4.4, 0.0, Vec2::new(8.4, 2.0));
        self.block(lintel, court + 11.4, court + 13.6, Shape::Box, m, shade, 7);
        for i in 0..7 {
            let step = facing(
                front - 3.4 - i as f32 * 0.8,
                0.0,
                Vec2::new(24.0 + i as f32, 0.5),
            );
            let top = court + 0.7 - i as f32 * 0.1;
            self.block(step, court - 2.0, top, Shape::Box, m, WHITE, 9);
        }
        self.gardens(court);
    }

    /// Beds of shalebark on both sides of the way to the Conclave, between low walls.
    fn gardens(&mut self, court: f32) {
        let m = Material::PaleLimestone;
        for bed in &self.city.plan.parks {
            for i in 0..bed.len() {
                let (a, b) = (bed[i], bed[(i + 1) % bed.len()]);
                let (a, b) = (a.extend(court + 0.75), b.extend(court + 0.75));
                self.sloped(a, b, 0.32, 1.6, Shape::Box, m, WHITE, 8);
            }
        }
        for i in 0..6 {
            for side in [-1.0f32, 1.0] {
                self.lamp(place(TOP_U + 14.0 + i as f32 * 15.0, side * 11.0), 3.6);
            }
        }
        // The brink of the court, open where the road comes up.
        let wide = half_width(TOP_U) - 6.0;
        let end = bend(BENDS - 1);
        let n = (wide / 5.0) as i32;
        for i in -n..n {
            let t = (i as f32 + 0.5) * wide / n as f32;
            let stairs = (0..STAIRS.len()).any(|i| (stair_at(TERRACES - 1, i) - t).abs() < 5.0);
            if stairs || (t - end.y).abs() < 16.0 {
                continue;
            }
            let rail = facing(TOP_U + 0.6, t, Vec2::new(wide / n as f32 * 0.5, 0.25));
            self.block(
                rail,
                court - 0.2,
                court + 1.1,
                Shape::Balustrade,
                m,
                WHITE,
                9,
            );
        }
    }
}
