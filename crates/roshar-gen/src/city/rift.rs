//! Rathalas: houses in rows on the ledges of the Rift, stairs between them, and hanging bridges from
//! one side to the other.

use super::*;
use crate::rift::*;

/// From the rim to the wall.
const BELT_M: f32 = 84.0;
/// Rows of houses on the rim: distance from it, and whether they face it.
const BELT: [(f32, bool); 5] = [
    (13.0, true),
    (22.0, false),
    (39.0, true),
    (48.0, false),
    (65.0, true),
];
/// Length of the stairs from one ledge to the next.
const FLIGHT_M: f32 = 21.0;
const KEEP_M: f32 = 34.0;
const ROPE: [f32; 3] = [0.52, 0.44, 0.34];

/// Runs along the cleft on one side, and round its end: `s` is `x` as far as that goes.
fn run(s: f32, side: f32, off: impl Fn(f32) -> f32) -> Vec2 {
    let x = s.min(HEAD_X);
    let d = off(x);
    let turn = ((s - x) / d.max(1.0)).min(FRAC_PI_2);
    point(x) + Vec2::new(turn.sin(), side * turn.cos()) * d
}

/// Where the stairs up from ledge `k` begin.
fn flights(side: f32, k: usize) -> impl Iterator<Item = f32> {
    let first = MOUTH_X + 45.0 + k as f32 * 47.0 + side * 21.0;
    (0..12)
        .map(move |i| first + i as f32 * 158.0)
        .filter(|&x| x + FLIGHT_M < 470.0)
}

impl Builder<'_> {
    pub(super) fn rift(&mut self) {
        for side in [-1.0f32, 1.0] {
            for k in 0..STEPS {
                self.ledge(side, k);
                let stairs: Vec<f32> = flights(side, k).collect();
                for x in stairs {
                    self.flight(side, k, x);
                }
            }
            for (off, inwards) in BELT {
                self.row(side, off, inwards);
            }
        }
        self.keep();
        // Rim to rim, and lower down where the cleft is wide.
        for (x, k) in [
            (-520.0, 2),
            (-455.0, 4),
            (-390.0, 6),
            (-300.0, 3),
            (-215.0, 5),
            (-150.0, 6),
            (-60.0, 2),
            (15.0, 4),
            (90.0, 6),
            (165.0, 3),
            (240.0, 5),
            (320.0, 6),
            (400.0, 4),
            (465.0, 6),
        ] {
            let end = |side: f32| {
                let d = if k == STEPS {
                    rim_half(x, side) + 2.5
                } else {
                    ledge(x, side, k).0 + 0.8
                };
                let p = point(x) + Vec2::new(0.0, side * d);
                p.extend(self.z(p) + 0.3)
            };
            let (a, b) = (end(-1.0), end(1.0));
            self.hanging(a, b, if k == STEPS { 2.2 } else { 1.5 });
        }
        self.quay();
    }

    /// Houses with their backs to the rock.
    fn ledge(&mut self, side: f32, k: usize) {
        if k == 0 {
            return;
        }
        let stairs: Vec<f32> = flights(side, k).collect();
        let below: Vec<f32> = flights(side, k - 1).collect();
        let mut s = MOUTH_X + 14.0;
        while s < HEAD_X + 60.0 {
            let x = s.min(HEAD_X);
            let mut dice = Dice::at(self.world, Vec2::new(s, side * k as f32), 0x51F1);
            let wide = dice.range(6.0, 10.5);
            let (from, to) = ledge(x, side, k);
            let depth = ((to - from) * 0.66).clamp(4.2, 9.0);
            let mid = s + wide * 0.5;
            s += wide + if dice.unit() < 0.12 { 3.0 } else { 0.1 };
            // Room for the stairs up, and for the head of those from below.
            let taken = stairs
                .iter()
                .any(|&f| mid + wide * 0.5 > f - 2.0 && mid - wide * 0.5 < f + FLIGHT_M + 1.0)
                || (below.iter())
                    .any(|&f| (mid - f - FLIGHT_M).abs() < wide * 0.5 + 0.5 && to - from < 11.0);
            if taken || to - from < 6.2 {
                continue;
            }
            let off = |x: f32| ledge(x, side, k).1 - depth * 0.5 - 0.1;
            let lot = self.along(mid, side, off, Vec2::new(wide, depth), true);
            let (lo, hi) = self.span(&lot);
            if hi - lo > STOREY_M * 1.3 {
                continue;
            }
            let storeys = 2 + which([0.22, 0.45, 0.33, 0.0], dice.unit()) as u32;
            self.house(lot, storeys, &mut dice);
            // Another row at the edge where there is room.
            if to - from > 16.5 && dice.unit() < 0.8 {
                let near = |x: f32| ledge(x, side, k).0 + 3.2;
                let lot = self.along(mid, side, near, Vec2::new(wide - 0.4, 5.6), false);
                self.house(lot, 1 + (dice.unit() < 0.5) as u32, &mut dice);
            }
        }
    }

    /// A lot on a run along the cleft, facing its middle or away from it.
    fn along(&self, s: f32, side: f32, off: impl Fn(f32) -> f32, size: Vec2, inwards: bool) -> Lot {
        let x = run(s + 3.0, side, &off) - run(s - 3.0, side, &off);
        // The front is towards local -y.
        let turn = if (side > 0.0) == inwards {
            0.0
        } else {
            TAU * 0.5
        };
        Lot {
            c: run(s, side, &off),
            half: size * 0.5,
            yaw: x.y.atan2(x.x) + turn,
        }
    }

    /// Houses between the rim and the wall.
    fn row(&mut self, side: f32, off: f32, inwards: bool) {
        const DEPTH_M: f32 = 8.6;
        let mut s = MOUTH_X + 30.0;
        let mut last: Option<Lot> = None;
        while s < HEAD_X + 400.0 {
            let mut dice = Dice::at(self.world, Vec2::new(s, side * off), 0x51F2);
            let wide = dice.range(6.5, 11.5);
            let mid = s + wide * 0.5;
            s += wide;
            let d = |x: f32| rim_half(x, side) + off;
            // Past the middle of the end, the other side goes on.
            if mid > HEAD_X && (mid - HEAD_X) / d(HEAD_X) > FRAC_PI_2 - 0.02 {
                break;
            }
            let lane = mid.rem_euclid(88.0) < 9.0;
            let lot = self.along(mid, side, d, Vec2::new(wide, DEPTH_M), inwards);
            let gate = (self.city.plan.gates.iter()).any(|g| {
                let to = *g - lot.c;
                to.length() < BELT_M + 6.0 && to.x.abs().min(to.y.abs()) < 9.0
            });
            let keep = lot.c.distance(self.seat()) < KEEP_M + 18.0;
            let (lo, hi) = self.span(&lot);
            if lane || gate || keep || hi - lo > STOREY_M || last.is_some_and(|l| l.overlaps(&lot))
            {
                continue;
            }
            last = Some(lot);
            let storeys = 1 + which(self.city.plan.style.storeys, dice.unit()) as u32;
            self.house(lot, storeys, &mut dice);
        }
    }

    /// Stone steps against the face behind ledge `k`.
    fn flight(&mut self, side: f32, k: usize, x0: f32) {
        let off = |x: f32| {
            if k == 0 {
                floor_half(x) - 1.2
            } else {
                ledge(x, side, k).1 - 1.0
            }
        };
        let (a, b) = (run(x0, side, off), run(x0 + FLIGHT_M, side, off));
        let above = |p: Vec2| p + Vec2::new(0.0, side * (FACE_M + 2.2));
        let (low, high) = (self.z(a), self.z(above(b)));
        let d = b - a;
        let treads = ((high - low) / STEP_M).ceil().max(1.0) as usize;
        for i in 0..treads {
            let t = (i as f32 + 0.5) / treads as f32;
            let c = a + d * t;
            let top = low + (high - low) * (i + 1) as f32 / treads as f32;
            let tread = Lot {
                c,
                half: Vec2::new(d.length() / treads as f32 * 0.52, 1.3),
                yaw: d.y.atan2(d.x),
            };
            let foot = low.min(self.z(c)) - 0.6;
            let m = Material::FieldStone;
            self.block(tread, foot, top, Shape::Box, m, [0.80, 0.74, 0.66], 9);
        }
        // A landing across the edge of the face.
        let landing = Lot {
            c: b + Vec2::new(0.6, side * (FACE_M * 0.5 + 0.8)),
            half: Vec2::new(1.4, FACE_M * 0.5 + 2.0),
            yaw: 0.0,
        };
        let m = Material::FieldStone;
        self.block(
            landing,
            high - 1.6,
            high + 0.05,
            Shape::Box,
            m,
            [0.80, 0.74, 0.66],
            9,
        );
    }

    /// A bridge that hangs from ropes between two pairs of posts.
    fn hanging(&mut self, a: Vec3, b: Vec3, half: f32) {
        let length = a.distance(b);
        let x = (b - a).truncate().normalize_or(Vec2::Y);
        let yaw = x.y.atan2(x.x);
        let sag = length * 0.055;
        let n = (length / 3.2).ceil() as usize;
        let at = |i: usize| {
            let t = i as f32 / n as f32;
            a.lerp(b, t) - Vec3::Z * (sag * 4.0 * t * (1.0 - t))
        };
        let tall = 3.0 + length * 0.028;
        for (end, out) in [(a, -1.0f32), (b, 1.0)] {
            for side in [-1.0f32, 1.0] {
                let p = end.truncate() + x * out * 0.6 + x.perp() * side * (half + 0.45);
                let stone = [0.70, 0.64, 0.56];
                let z = self.z(p).min(end.z);
                self.column(
                    p,
                    z - 1.5,
                    end.z + tall,
                    (0.62, 0.46),
                    Material::DarkAshlar,
                    stone,
                    8,
                );
                self.column(
                    p,
                    end.z + tall,
                    end.z + tall + 0.5,
                    (0.72, 0.5),
                    Material::Bronze,
                    [0.80, 0.62, 0.42],
                    9,
                );
                // The rope goes on to the ground behind.
                let back = p + x * out * tall * 1.1;
                let foot = back.extend(self.z(back) - 0.2);
                self.sloped(
                    p.extend(end.z + tall),
                    foot,
                    0.10,
                    0.2,
                    Shape::Box,
                    Material::Timber,
                    ROPE,
                    9,
                );
            }
        }
        for i in 0..n {
            let (p, q) = (at(i), at(i + 1));
            let shade = 0.72 + 0.12 * ((i * 7) % 5) as f32 / 4.0;
            let wood = [0.92 * shade, 0.76 * shade, 0.58 * shade];
            self.sloped(p, q, half, 0.16, Shape::Box, Material::Timber, wood, 7);
            for side in [-1.0f32, 1.0] {
                let edge = (x.perp() * side * (half + 0.15)).extend(0.0);
                // The ropes that carry it come down from the posts, close to the deck in the middle.
                let up = |i: usize| {
                    let t = (i as f32 / n as f32 - 0.5).abs() * 2.0;
                    Vec3::Z * (1.15 + (tall - 1.15) * t * t)
                };
                let (r, s) = (p + edge + up(i), q + edge + up(i + 1));
                self.sloped(r, s, 0.08, 0.16, Shape::Box, Material::Timber, ROPE, 8);
                let hanger = p + edge;
                let line = Lot {
                    c: hanger.truncate(),
                    half: Vec2::splat(0.045),
                    yaw,
                };
                self.block(line, p.z - 0.1, r.z, Shape::Box, Material::Timber, ROPE, 10);
            }
        }
    }

    fn seat(&self) -> Vec2 {
        point(HEAD_X) + Vec2::new(rim_half(HEAD_X, 1.0) + 30.0, 0.0)
    }

    /// The house of the highlord, at the end of the cleft and above it.
    fn keep(&mut self) {
        let c = self.seat();
        let z = self.z(c);
        let stone = [0.72, 0.68, 0.62];
        let banner = self.city.plan.style.banner;
        let lot = |x: f32, y: f32, hx: f32, hy: f32| Lot {
            c: c + Vec2::new(x, y),
            half: Vec2::new(hx, hy),
            yaw: 0.0,
        };
        let m = Material::DarkAshlar;
        self.block(
            lot(0.0, 0.0, 26.0, 33.0),
            z - 6.0,
            z + 2.2,
            Shape::Box,
            m,
            stone,
            6,
        );
        self.block(
            lot(4.0, 0.0, 15.0, 22.0),
            z + 2.2,
            z + 18.7,
            Shape::Box,
            Material::Facade,
            stone,
            6,
        );
        self.block(
            lot(4.0, 0.0, 16.0, 23.0),
            z + 18.7,
            z + 20.0,
            Shape::Box,
            m,
            stone,
            6,
        );
        self.block(
            lot(6.0, 0.0, 9.5, 13.0),
            z + 20.0,
            z + 28.3,
            Shape::Box,
            Material::Facade,
            stone,
            6,
        );
        let hall = Lot {
            yaw: FRAC_PI_2,
            ..lot(6.0, 0.0, 13.8, 10.3)
        };
        self.block(
            hall,
            z + 28.3,
            z + 36.0,
            Shape::HipRoof,
            Material::StormRoof,
            [0.62, 0.52, 0.46],
            6,
        );
        for (x, y) in [(-22.0, -29.0), (-22.0, 29.0), (22.0, -29.0), (22.0, 29.0)] {
            self.tower(c + Vec2::new(x, y), z - 6.0, z + 25.0, 5.0, stone);
        }
        for y in [-9.0f32, 0.0, 9.0] {
            self.block(
                lot(-11.3, y, 0.08, 1.6),
                z + 7.0,
                z + 18.0,
                Shape::Box,
                Material::Canvas,
                banner,
                8,
            );
        }
        // A broad stair on the side of the cleft.
        for i in 0..8 {
            let top = z + 2.2 - i as f32 * 0.28;
            let step = lot(-26.4 - i as f32 * 0.7, 0.0, 0.4, 9.0);
            self.block(step, z - 6.0, top, Shape::Box, m, stone, 9);
        }
    }

    /// Jetties, cranes and sheds at the mouth.
    fn quay(&mut self) {
        let floor = floor_half(MOUTH_X);
        for y in [-floor * 0.6, floor * 0.6] {
            let foot = point(MOUTH_X - 62.0) + Vec2::new(0.0, y);
            let z = self.z(foot);
            let wood = Material::Timber;
            self.column(foot, z - 1.0, z + 8.5, (0.45, 0.32), wood, [0.6; 3], 8);
            let tip = foot.extend(z + 9.5) + Vec3::new(-7.0, 0.0, 2.0);
            self.sloped(
                foot.extend(z + 6.5),
                tip,
                0.22,
                0.45,
                Shape::Box,
                wood,
                [0.62; 3],
                8,
            );
            let rope = Lot {
                c: tip.truncate(),
                half: Vec2::splat(0.05),
                yaw: 0.0,
            };
            self.block(rope, z + 1.0, tip.z, Shape::Box, wood, ROPE, 10);
        }
    }
}
