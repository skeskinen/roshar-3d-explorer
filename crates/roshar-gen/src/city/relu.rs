//! The village on top of Relu-na, one of the islands of the Reshi Sea that walk. From Words of Radiance: a landing
//! below, a long climb, people and a king above among trees. How they build is ours: round huts with roofs of leaves
//! on platforms, bright cloth, a hall open to all sides, and swinging lifts over the edge.

use super::*;

/// The island is an ellipse, turned by this much, with these half axes. As in `geology`.
const TURN: f32 = 0.314_159;
const AXES: Vec2 = Vec2::new(252.0, 150.0);
/// Of the king, in shares of the axes.
const HALL: Vec2 = Vec2::new(0.02, 0.06);
const POLE: [f32; 3] = [0.82, 0.68, 0.50];
const LEAVES: [[f32; 3]; 4] = [
    [0.86, 0.76, 0.44],
    [0.74, 0.70, 0.38],
    [0.92, 0.78, 0.50],
    [0.66, 0.68, 0.40],
];
const CLOTH: [[f32; 3]; 6] = [
    [0.92, 0.30, 0.26],
    [0.98, 0.72, 0.22],
    [0.16, 0.62, 0.66],
    [0.88, 0.40, 0.62],
    [0.40, 0.70, 0.34],
    [0.94, 0.90, 0.80],
];

/// A place on the island: shares of its half axes to our metres.
fn on(u: f32, v: f32) -> Vec2 {
    Vec2::from_angle(TURN).rotate(Vec2::new(u, v) * AXES)
}

/// Middle and radius of every hut. The paths along the back of the island and to the landing stay free.
fn huts() -> Vec<(Vec2, f32)> {
    let mut huts: Vec<(Vec2, f32)> = Vec::new();
    for i in 1..90 {
        let r = 0.60 * (i as f32 / 90.0).sqrt();
        let p = Vec2::from_angle(i as f32 * 2.399) * r;
        let c = on(p.x, p.y);
        let path = p.y.abs() < 0.055 || (p.x.abs() < 0.05 && p.y < 0.0);
        let near = huts.iter().any(|(q, _)| q.distance(c) < 14.5);
        if !path && !near && c.distance(on(HALL.x, HALL.y)) > 27.0 {
            huts.push((c, Dice(hash2(0x4E01, i, 0)).range(2.9, 4.6)));
        }
    }
    huts
}

/// Paths and the ground around houses. Trees and shrubs keep the rest.
pub(super) fn ground() -> impl Fn(Vec2) -> CityGround {
    let huts = huts();
    move |p| {
        let q = Vec2::from_angle(-TURN).rotate(p) / AXES;
        let wild = crate::noise::grad_noise2(0x4E05, p.as_dvec2() / 9.0) * 2.4;
        if q.length() > 0.62 {
            return CityGround::Outside;
        }
        let along = q.y.abs() * AXES.y;
        let down = if q.y < 0.0 {
            q.x.abs() * AXES.x
        } else {
            f32::MAX
        };
        if along.min(down) < 2.6 + wild * 0.5 {
            return CityGround::Street;
        }
        let home = (huts.iter()).any(|(c, r)| p.distance(*c) < r + 3.4 + wild);
        if home || p.distance(on(HALL.x, HALL.y)) < 24.0 + wild {
            CityGround::Yard
        } else {
            CityGround::Outside
        }
    }
}

impl Builder<'_> {
    pub(super) fn relu_na(&mut self) {
        let hall = on(HALL.x, HALL.y);
        self.long_hall(hall);
        for (c, size) in huts() {
            let lot = Lot {
                c,
                half: Vec2::splat(size),
                yaw: 0.0,
            };
            let (lo, hi) = self.span(&lot);
            if hi - lo < 5.5 {
                let mut dice = Dice::at(self.world, c, 0x4E04);
                let door = (hall - c).to_angle() + dice.range(-0.5, 0.5);
                self.round_hut(c, size, door, &mut dice);
            }
        }
        self.climb();
        self.landing();
        // Lifts over the edge, for baskets of fish and for whoever dares.
        for (u, v) in [(-0.30f32, 0.63f32), (0.34, 0.60), (0.40, -0.58)] {
            let p = on(u, v);
            self.crane(p, (on(u * 1.02, v * 1.2) - p).normalize());
        }
        for k in 0..16 {
            let u = -0.52 + k as f32 * 0.07;
            if u.abs() > 0.12 {
                let mut dice = Dice(hash2(0x4E02, k, 0));
                let p = on(u, if k % 2 == 0 { 0.055 } else { -0.055 });
                let tint = dice.pick(&CLOTH);
                self.banner(p, dice.range(-0.6, 0.6), dice.range(5.0, 7.5), tint);
            }
        }
    }

    /// Eight poles with a floor, a woven wall on three sides and a roof of leaves that comes far down.
    fn round_hut(&mut self, c: Vec2, r: f32, door: f32, dice: &mut Dice) {
        let lot = Lot {
            c,
            half: Vec2::splat(r),
            yaw: 0.0,
        };
        let (lo, hi) = self.span(&lot);
        let floor = hi + dice.range(0.35, 0.9);
        let wood = Material::Timber;
        for k in 0..8 {
            let p = c + Vec2::from_angle(door + (k as f32 + 0.5) * TAU / 8.0) * (r - 0.25);
            self.column(p, lo - 0.6, floor + 2.5, (0.16, 0.13), wood, POLE, 9);
        }
        self.column(c, floor - 0.28, floor, (r + 0.7, r + 0.7), wood, POLE, 8);
        let woven = dice.pick(&[[0.86, 0.74, 0.48], [0.76, 0.62, 0.42]]);
        for k in 1..8 {
            let a = door + k as f32 * TAU / 8.0;
            let wall = Lot {
                c: c + Vec2::from_angle(a) * (r - 0.45),
                half: Vec2::new(0.07, r * 0.40),
                yaw: a,
            };
            let open = dice.unit() < 0.2;
            let high = if open { 0.9 } else { 2.3 };
            self.block(
                wall,
                floor,
                floor + high,
                Shape::Box,
                Material::StormRoof,
                woven,
                8,
            );
        }
        let leaves = dice.pick(&LEAVES);
        let roof = Material::StormRoof;
        let eaves = floor + 1.95;
        self.column(
            c,
            eaves,
            eaves + r * 0.62,
            (r + 1.3, r * 0.62),
            roof,
            leaves,
            7,
        );
        let tone = leaves.map(|v| v * 1.12);
        self.column(
            c,
            eaves + r * 0.62,
            eaves + r * 1.25,
            (r * 0.66, 0.12),
            roof,
            tone,
            7,
        );
        // Cloth against the sun over the way in, and steps.
        let out = Vec2::from_angle(door);
        let tint = dice.pick(&CLOTH);
        let porch = Lot {
            c: c + out * (r + 1.7),
            half: Vec2::new(1.6, 1.5),
            yaw: door,
        };
        let from = (c + out * (r + 0.2)).extend(floor + 2.5);
        let to = (c + out * (r + 3.3)).extend(floor + 1.9);
        self.sloped(from, to, 1.5, 0.05, Shape::Box, Material::Canvas, tint, 8);
        for s in [-1.0f32, 1.0] {
            let p = c + out * (r + 3.2) + out.perp() * s * 1.45;
            self.column(
                p,
                self.z(p) - 0.4,
                floor + 1.95,
                (0.09, 0.08),
                wood,
                POLE,
                9,
            );
        }
        let ground = self.z(porch.c);
        let n = ((floor - ground) / 0.3).ceil().max(1.0) as i32;
        for i in 0..n.min(14) {
            let step = Lot {
                c: c + out * (r + 0.95 + i as f32 * 0.34),
                half: Vec2::new(0.18, 0.8),
                yaw: door,
            };
            let top = floor - (i + 1) as f32 * 0.28;
            self.block(step, top - 0.12, top, Shape::Box, wood, POLE, 10);
        }
        if dice.unit() < 0.5 {
            let bed = Lot {
                c: c - out * (r + 3.4),
                half: Vec2::new(1.3, dice.range(1.6, 2.6)),
                yaw: door,
            };
            let (a, b) = self.span(&bed);
            if b - a < 1.0 {
                self.block(
                    bed,
                    a - 0.3,
                    b + 0.45,
                    Shape::Box,
                    wood,
                    POLE.map(|v| v * 0.8),
                    9,
                );
                let green = Lot {
                    half: bed.half - 0.15,
                    ..bed
                };
                let crop = [0.52, 0.72, 0.30];
                self.block(green, b, b + 0.9, Shape::Box, Material::Crop, crop, 9);
            }
        }
    }

    /// Where the king sits: two roofs, one above the other, on tall poles.
    fn long_hall(&mut self, c: Vec2) {
        let lot = Lot {
            c,
            half: Vec2::new(16.0, 8.0),
            yaw: TURN,
        };
        let (lo, hi) = self.span(&lot);
        let floor = hi + 0.8;
        let wood = Material::Timber;
        let x = Vec2::from_angle(TURN);
        let at = |a: f32, b: f32| c + x * a + x.perp() * b;
        for (k, by) in [1.6f32, 0.8, 0.0].into_iter().enumerate() {
            let deck = Lot {
                half: lot.half + by + 0.8,
                ..lot
            };
            let top = floor - 0.5 + k as f32 * 0.25;
            self.block(
                deck,
                lo - 0.8,
                top,
                Shape::Box,
                wood,
                POLE.map(|v| v * 0.92),
                7,
            );
        }
        for i in 0..7 {
            for side in [-1.0f32, 1.0] {
                let p = at((i as f32 - 3.0) * 4.9, side * 7.2);
                self.column(p, floor - 0.5, floor + 4.6, (0.30, 0.24), wood, POLE, 7);
                let q = at((i as f32 - 3.0) * 4.9, side * 3.4);
                self.column(
                    q,
                    floor - 0.5,
                    floor + 8.2,
                    (0.34, 0.26),
                    wood,
                    [0.70, 0.34, 0.26],
                    7,
                );
            }
        }
        let leaves = LEAVES[0];
        let low = Lot {
            half: Vec2::new(18.5, 10.6),
            ..lot
        };
        self.block(
            low,
            floor + 3.6,
            floor + 8.8,
            Shape::HipRoof,
            Material::StormRoof,
            leaves,
            6,
        );
        let upper = Lot {
            half: Vec2::new(14.0, 5.8),
            ..lot
        };
        let tone = leaves.map(|v| v * 1.12);
        let skin = Material::StormRoof;
        self.block(
            upper,
            floor + 7.6,
            floor + 12.6,
            Shape::GableRoof,
            skin,
            tone,
            6,
        );
        let seat = Lot {
            c: at(-11.0, 0.0),
            half: Vec2::new(1.6, 2.6),
            yaw: TURN,
        };
        self.block(
            seat,
            floor - 0.1,
            floor + 0.7,
            Shape::Box,
            wood,
            [0.70, 0.34, 0.26],
            8,
        );
        for (i, tint) in CLOTH.into_iter().enumerate() {
            let hang = Lot {
                c: at((i as f32 - 2.5) * 4.9, 7.3),
                half: Vec2::new(1.5, 0.04),
                yaw: TURN,
            };
            self.block(
                hang,
                floor + 1.4,
                floor + 4.0,
                Shape::Box,
                Material::Canvas,
                tint,
                8,
            );
        }
        for i in 0..5 {
            let p = at((i as f32 - 2.0) * 5.6, 0.0);
            self.column(p, floor - 0.1, floor + 0.45, (1.3, 1.3), wood, POLE, 9);
        }
    }

    /// A stair of planks that goes up to and fro from the landing.
    fn climb(&mut self) {
        let turns = [
            on(-0.10, -0.93),
            on(0.16, -0.86),
            on(-0.14, -0.77),
            on(0.13, -0.69),
            on(-0.04, -0.61),
            on(0.0, -0.50),
        ];
        let wood = Material::Timber;
        for pair in turns.windows(2) {
            let d = pair[1] - pair[0];
            let n = (d.length() / 0.55).ceil() as usize;
            let side = d.normalize().perp();
            for i in 0..=n {
                let c = pair[0] + d * (i as f32 / n as f32);
                let wide = [-1.1f32, 0.0, 1.1].map(|s| self.z(c + side * s));
                let top = wide.into_iter().fold(f32::MIN, f32::max) + 0.22;
                let step = Lot {
                    c,
                    half: Vec2::new(0.31, 1.25),
                    yaw: d.to_angle(),
                };
                self.block(step, top - 0.18, top, Shape::Box, wood, POLE, 9);
                if i % 5 == 0 {
                    for s in [-1.0f32, 1.0] {
                        let p = c + side * s * 1.2;
                        self.column(p, self.z(p) - 0.5, top + 1.0, (0.09, 0.08), wood, POLE, 10);
                    }
                }
            }
            let rest = Lot {
                c: pair[1],
                half: Vec2::splat(1.9),
                yaw: d.to_angle(),
            };
            let (lo, hi) = self.span(&rest);
            self.block(rest, lo - 0.4, hi + 0.25, Shape::Box, wood, POLE, 9);
        }
    }

    /// Boats with a float at one side, made fast at a pier on the side away from the storms.
    fn landing(&mut self) {
        let (a, b) = (on(-0.10, -0.98), on(-0.10, -1.36));
        let d = (b - a).normalize();
        let wood = Material::Timber;
        let n = (a.distance(b) / 2.4) as usize;
        for i in 0..=n {
            let c = a.lerp(b, i as f32 / n as f32);
            let plank = Lot {
                c,
                half: Vec2::new(1.17, 1.6),
                yaw: d.to_angle(),
            };
            self.block(plank, 2.25, 2.45, Shape::Box, wood, POLE, 8);
            for s in [-1.0f32, 1.0] {
                let p = c + d.perp() * s * 1.5;
                self.column(p, -4.0, 3.3, (0.17, 0.14), wood, POLE.map(|v| v * 0.8), 9);
            }
        }
        for i in 0..7 {
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            let mut dice = Dice(hash2(0x4E03, i, 0));
            let c = a.lerp(b, 0.28 + i as f32 * 0.11) + d.perp() * side * dice.range(5.0, 6.5);
            let boat = Lot {
                c,
                half: Vec2::new(dice.range(3.6, 5.0), 0.62),
                yaw: d.to_angle() + dice.range(-0.12, 0.12),
            };
            let tint = dice.pick(&CLOTH).map(|v| v * 0.8 + 0.1);
            self.block(boat, -0.35, 0.85, Shape::Hull, wood, tint, 8);
            let out = Vec2::from_angle(boat.yaw).perp() * side;
            let float = Lot {
                c: c + out * 2.3,
                half: Vec2::new(2.4, 0.16),
                yaw: boat.yaw,
            };
            self.block(float, 0.02, 0.32, Shape::Box, wood, POLE, 9);
            for k in [-1.2f32, 1.2] {
                let arm = Lot {
                    c: c + out * 1.15 + Vec2::from_angle(boat.yaw) * k,
                    half: Vec2::new(0.07, 1.3),
                    yaw: boat.yaw,
                };
                self.block(arm, 0.62, 0.74, Shape::Box, wood, POLE, 10);
            }
        }
    }
}
