//! Urithiru, the tower of the Knights Radiant: ten tiers with fields on their roofs, open to the
//! west; wings and a window as high as the tower in the east; the great hall and the atrium inside;
//! and the plaza with the ten Oathgates.
//!
//! The arrangement and its proportions follow the study "Urithiru at Dusk" by tsubasawolfy. All
//! parts are our own. Metres from `tower_ground::CENTER`, x to the east and z over the plaza.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::OnceLock;

use glam::{Quat, Vec2, Vec3};
use roshar_pack::{Material, SettlementKind, Shape, Solid, Tower, WorldPack};

use crate::habitation::EmitArea;
use crate::noise::{splitmix64, u64_to_f32};
use crate::tower_ground::{CENTER, PLAZA_END_X, PLAZA_HALF_M, PLAZA_M, shelf};

type Tint = [f32; 3];

const FLOOR_M: f32 = 4.572;
/// Eighteen floors.
const TIER_M: f32 = FLOOR_M * 18.0;
/// Radius of each tier, and how far its centre lies west of the flat eastern side.
const TIERS: [(f32, f32); 10] = [
    (380.0, 95.0),
    (330.0, 90.0),
    (240.0, 80.0),
    (195.0, 74.0),
    (165.0, 68.0),
    (138.0, 62.0),
    (118.0, 58.0),
    (98.0, 54.0),
    (82.0, 51.0),
    (60.0, 48.5),
];
/// Tiers the great hall goes through, and those the atrium does.
const HALL_TIERS: usize = 2;
const ATRIUM_TIERS: usize = 7;
const HALL_HALF_M: f32 = 22.0;
const ATRIUM_HALF_M: f32 = 35.0;
const ATRIUM_WEST_X: f32 = -58.0;
/// Between two galleries.
const GALLERY_M: f32 = FLOOR_M * 2.0;
/// The wings beside the window: from the atrium outwards, and to the east.
const WING_Y: (f32, f32) = (35.0, 87.0);
const WING_X: f32 = 36.0;
const WING_TIERS: usize = 8;
/// The masses stand this far behind the face of the walls.
const INSET_M: f32 = 3.0;
const BAY_M: f32 = 13.6;
/// Middle of the ring of Oathgates, its half axes, and the size of a platform.
const RING_C: Vec2 = Vec2::new(-890.0, 0.0);
const RING: Vec2 = Vec2::new(330.0, 236.0);
const PLATFORM_M: f32 = 55.0;

/// Where one of the ten Oathgates stands, from the middle of the tower.
pub(crate) fn oathgate(i: usize) -> Vec2 {
    let a = (18.0 + 36.0 * i as f32).to_radians();
    RING_C + Vec2::from_angle(a) * RING
}

const STONE: Tint = [0.96, 0.84, 0.70];
const TRIM: Tint = [1.04, 0.93, 0.80];
const SHADE: Tint = [0.76, 0.67, 0.58];
/// Stone inside, in the light of the lamps.
const WARM: Tint = [1.55, 1.12, 0.72];
const BRONZE: Tint = [0.86, 0.66, 0.42];
const TEAL: Tint = [0.62, 1.30, 1.22];
const GLASS: Tint = [1.0, 1.0, 1.0];
const LAMP: Tint = [1.0, 0.74, 0.40];
/// Towerlight.
const SPHERE: Tint = [0.45, 1.0, 0.86];
const WATER: Tint = [0.5, 0.83, 0.9];
const LIME: Material = Material::PaleLimestone;

/// A place on a wall: a point of its face, and the way out.
#[derive(Clone, Copy)]
struct Place {
    p: Vec2,
    out: Vec2,
}

impl Place {
    fn new(p: Vec2, out: Vec2) -> Self {
        Self {
            p,
            out: out.normalize(),
        }
    }
    fn along(self) -> Vec2 {
        Vec2::new(-self.out.y, self.out.x)
    }
    fn at(self, along: f32, out: f32) -> Vec2 {
        self.p + self.along() * along + self.out * out
    }
    fn moved(self, along: f32, out: f32) -> Self {
        Self {
            p: self.at(along, out),
            ..self
        }
    }
    /// Turns local -y outwards.
    fn rot(self) -> Quat {
        let x = self.along();
        Quat::from_rotation_z(x.y.atan2(x.x))
    }
}

/// Outline of one side of a tier, from the west round to the flat east.
struct Side {
    r: f32,
    c: f32,
    /// Distance of the start from the axis.
    gap: f32,
    side: f32,
    /// Lengths up to the points of the curve.
    steps: Vec<f32>,
}

impl Side {
    const N: usize = 256;

    fn new(tier: usize, side: f32) -> Self {
        let (r, c) = TIERS[tier];
        let gap = if tier < HALL_TIERS { HALL_HALF_M } else { 0.0 };
        let mut out = Self {
            r,
            c,
            gap,
            side,
            steps: vec![0.0],
        };
        for i in 0..Self::N {
            let t = |i: usize| i as f32 / Self::N as f32 * FRAC_PI_2;
            let d = out.curve(t(i)).p.distance(out.curve(t(i + 1)).p);
            out.steps.push(out.steps[i] + d);
        }
        out
    }
    fn curve(&self, a: f32) -> Place {
        let (s, c) = a.sin_cos();
        let b = self.r - self.gap;
        Place::new(
            Vec2::new(-self.c - self.r * c, self.side * (self.gap + b * s)),
            Vec2::new(-c / self.r, self.side * s / b),
        )
    }
    fn bend(&self) -> f32 {
        self.steps[Self::N]
    }
    fn length(&self) -> f32 {
        self.bend() + self.c
    }
    fn at(&self, s: f32) -> Place {
        if s >= self.bend() {
            let x = (s - self.bend() - self.c).min(0.0);
            return Place::new(Vec2::new(x, self.side * self.r), Vec2::Y * self.side);
        }
        let i = (self.steps.partition_point(|&l| l <= s)).clamp(1, Self::N) - 1;
        let t = (s - self.steps[i]) / (self.steps[i + 1] - self.steps[i]);
        self.curve((i as f32 + t) / Self::N as f32 * FRAC_PI_2)
    }
}

#[derive(Default)]
struct Works {
    solids: Vec<Solid>,
}

fn dice(a: f32, b: f32, salt: u64) -> f32 {
    let key = ((a * 8.0) as i64 as u64) ^ ((b * 8.0) as i64 as u64).rotate_left(32);
    u64_to_f32(splitmix64(key ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
}

fn scaled(t: Tint, k: f32) -> Tint {
    t.map(|c| c * k)
}

impl Works {
    #[allow(clippy::too_many_arguments)]
    fn put(
        &mut self,
        pos: Vec3,
        rot: Quat,
        half: Vec3,
        shape: Shape,
        material: Material,
        tint: Tint,
        min_lod: u8,
    ) {
        self.solids.push(Solid {
            pos,
            rot,
            half,
            shape,
            material,
            tint,
            min_lod,
        });
    }

    /// Box between two corners.
    fn slab(&mut self, a: Vec3, b: Vec3, material: Material, tint: Tint, lod: u8) {
        let half = (b - a).abs() * 0.5;
        let rot = Quat::IDENTITY;
        self.put((a + b) * 0.5, rot, half, Shape::Box, material, tint, lod);
    }

    /// Part of a wall around `at`: `wide` along it, from `from` to `to` outwards.
    #[allow(clippy::too_many_arguments)]
    fn part(
        &mut self,
        at: Place,
        wide: f32,
        (from, to): (f32, f32),
        (z0, z1): (f32, f32),
        shape: Shape,
        material: Material,
        tint: Tint,
        lod: u8,
    ) {
        self.put(
            at.at(0.0, (from + to) * 0.5).extend((z0 + z1) * 0.5),
            at.rot(),
            Vec3::new(wide * 0.5, (to - from) * 0.5, (z1 - z0) * 0.5),
            shape,
            material,
            tint,
            lod,
        );
    }

    /// Round arch of the full width `wide` with its springing at `z`. Returns the height of its top.
    fn arch(
        &mut self,
        at: Place,
        wide: f32,
        depth: (f32, f32),
        z: f32,
        tint: Tint,
        lod: u8,
    ) -> f32 {
        let top = z + wide * 0.5;
        self.part(at, wide, depth, (z, top), Shape::Arch, LIME, tint, lod);
        top
    }

    fn column(&mut self, p: Vec2, z: (f32, f32), r: (f32, f32), m: Material, tint: Tint, lod: u8) {
        let half = Vec3::new(r.0, r.1, (z.1 - z.0) * 0.5);
        let at = p.extend((z.0 + z.1) * 0.5);
        self.put(at, Quat::IDENTITY, half, Shape::Cylinder, m, tint, lod);
    }

    fn dome(&mut self, p: Vec2, z: f32, r: f32, high: f32, tint: Tint, lod: u8) {
        let half = Vec3::new(r, r, high * 0.5);
        let at = p.extend(z + high * 0.5);
        let m = Material::StormRoof;
        self.put(at, Quat::IDENTITY, half, Shape::Dome, m, tint, lod);
    }

    /// Quarter of a disc from `corner` towards the signs of `reach`, whose size is its half axes.
    fn quarter(
        &mut self,
        corner: Vec2,
        reach: Vec2,
        (z0, z1): (f32, f32),
        m: Material,
        tint: Tint,
        lod: u8,
    ) {
        let half = reach.abs() * 0.5;
        let (turns, half) = match (reach.x > 0.0, reach.y > 0.0) {
            (false, true) => (0.0, half),
            (false, false) => (1.0, Vec2::new(half.y, half.x)),
            (true, false) => (2.0, half),
            (true, true) => (3.0, Vec2::new(half.y, half.x)),
        };
        self.put(
            (corner + reach * 0.5).extend((z0 + z1) * 0.5),
            Quat::from_rotation_z(turns * FRAC_PI_2),
            half.extend((z1 - z0) * 0.5),
            Shape::Quarter,
            m,
            tint,
            lod,
        );
    }

    fn disc(&mut self, c: Vec2, r: f32, z: (f32, f32), m: Material, tint: Tint, lod: u8) {
        for (x, y) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            self.quarter(c, Vec2::new(x, y) * r, z, m, tint, lod);
        }
    }

    /// Bar between two points.
    fn beam(&mut self, a: Vec3, b: Vec3, half: Vec2, m: Material, tint: Tint, lod: u8) {
        let d = b - a;
        let flat = d.truncate();
        let rot = Quat::from_rotation_z(flat.y.atan2(flat.x))
            * Quat::from_rotation_y(-d.z.atan2(flat.length()));
        let half = Vec3::new(d.length() * 0.5, half.x, half.y);
        self.put((a + b) * 0.5, rot, half, Shape::Box, m, tint, lod);
    }

    fn lamp(&mut self, p: Vec2, z: f32, high: f32, tint: Tint) {
        self.column(p, (z, z + 0.6), (0.5, 0.36), Material::Bronze, BRONZE, 10);
        self.column(p, (z, z + high), (0.17, 0.11), Material::Bronze, BRONZE, 10);
        let bulb = Vec3::new(0.42, 0.42, 0.62);
        self.put(
            p.extend(z + high + 0.5),
            Quat::IDENTITY,
            bulb,
            Shape::Rock,
            Material::StormlightGlass,
            tint,
            9,
        );
    }

    // -----------------------------------------------------------------------------------------
    // Masses: what is seen from afar, and what stands behind the walls near by
    // -----------------------------------------------------------------------------------------

    fn masses(&mut self) {
        let m = Material::Glass;
        for (k, &(r, c)) in TIERS.iter().enumerate() {
            let (z0, z1) = (k as f32 * TIER_M, (k + 1) as f32 * TIER_M);
            let hall = k < HALL_TIERS;
            let gap = if hall { HALL_HALF_M + 2.5 } else { 0.0 };
            let foot = if k == 0 { z0 - 30.0 } else { z0 };
            // The roofs of the tiers below are open where this one stands.
            let body = (foot, z1 - 0.8);
            let roof = (z1 - 0.8, z1);
            for side in [-1.0f32, 1.0] {
                let corner = Vec2::new(-c, side * gap);
                let a = r - INSET_M;
                self.quarter(corner, Vec2::new(-a, side * (a - gap)), body, m, GLASS, 0);
                let edge = r + 0.4;
                let reach = Vec2::new(-edge, side * edge);
                let start = Vec2::new(-c, side * gap);
                self.quarter(start, reach - Vec2::Y * side * gap, roof, LIME, SHADE, 0);
                if hall {
                    // Over the hall, as far as the next tier.
                    let (next, off) = TIERS[k + 1];
                    self.slab(
                        Vec3::new(-c - edge, 0.0, roof.0),
                        Vec3::new(-off - next + 1.0, side * gap, roof.1),
                        LIME,
                        SHADE,
                        0,
                    );
                }
                let inner = if k < ATRIUM_TIERS {
                    ATRIUM_HALF_M + 2.5
                } else {
                    0.0
                };
                self.slab(
                    Vec3::new(-c, side * inner, body.0),
                    Vec3::new(-INSET_M, side * a, body.1),
                    m,
                    GLASS,
                    0,
                );
                self.slab(
                    Vec3::new(-c, side * inner, roof.0),
                    Vec3::new(0.0, side * edge, roof.1),
                    LIME,
                    SHADE,
                    0,
                );
                if k < ATRIUM_TIERS {
                    // West of the atrium.
                    self.slab(
                        Vec3::new(-c - 1.0, side * gap, body.0),
                        Vec3::new(ATRIUM_WEST_X - 2.5, side * (inner + 1.0), z1),
                        LIME,
                        SHADE,
                        0,
                    );
                }
            }
        }
        // The wings.
        let top = WING_TIERS as f32 * TIER_M;
        for side in [-1.0f32, 1.0] {
            let (y0, y1) = (WING_Y.0 + 2.5, WING_Y.1 - INSET_M);
            let mid = (WING_Y.0 + WING_Y.1) * 0.5;
            let r = (y1 - y0) * 0.5;
            self.slab(
                Vec3::new(-10.0, side * y0, -80.0),
                Vec3::new(WING_X, side * y1, top - 0.8),
                m,
                GLASS,
                0,
            );
            let c = Vec2::new(WING_X, side * mid);
            for up in [-1.0f32, 1.0] {
                self.quarter(c, Vec2::new(r, up * r), (-80.0, top - 0.8), m, GLASS, 0);
                let edge = (WING_Y.1 - WING_Y.0) * 0.5 + 0.4;
                let roof = (top - 0.8, top);
                self.quarter(c, Vec2::new(edge, up * edge), roof, LIME, SHADE, 0);
            }
            self.slab(
                Vec3::new(-4.0, side * (WING_Y.0 - 0.4), top - 0.8),
                Vec3::new(WING_X, side * (WING_Y.1 + 0.4), top),
                LIME,
                SHADE,
                0,
            );
        }
        self.window_glass();
    }

    // -----------------------------------------------------------------------------------------
    // Walls
    // -----------------------------------------------------------------------------------------

    /// One bay of a tier: an arcade, a window over ten floors with its arch, and a gallery on top.
    fn bay(&mut self, at: Place, w: f32, z: f32, tone: f32) {
        let stone = scaled(STONE, tone);
        let trim = scaled(TRIM, tone);
        let lod = 6;
        let edge = at.moved(-w * 0.5, 0.0);
        let full = w + 0.06;
        // Plinth, then arches in pairs.
        self.part(
            at,
            full,
            (-3.0, 0.7),
            (z, z + 2.6),
            Shape::Box,
            LIME,
            trim,
            lod,
        );
        let half = w * 0.5;
        for x in [-0.25f32, 0.25] {
            let place = at.moved(x * w, 0.0);
            self.arch(place, half, (-2.6, -0.3), z + 11.6, stone, 8);
        }
        for place in [edge, at] {
            self.part(
                place,
                1.15,
                (-2.6, -0.2),
                (z + 2.6, z + 11.7),
                Shape::Box,
                LIME,
                stone,
                8,
            );
        }
        let low = (z + 2.6, z + 2.6 + FLOOR_M * 3.0 - 1.0);
        self.part(
            at,
            w,
            (-2.95, -1.8),
            low,
            Shape::Pane,
            Material::Glass,
            GLASS,
            7,
        );
        self.part(
            at,
            full,
            (-3.0, 0.5),
            (z + 15.0, z + 17.2),
            Shape::Box,
            LIME,
            trim,
            lod,
        );
        // The tall window between its pilasters, with a second, lower order beside them.
        let sill = z + 17.2;
        let open = w - 2.1;
        let spring = sill + 40.0;
        self.part(
            edge,
            2.1,
            (-3.0, 1.0),
            (z + 2.0, z + 71.0),
            Shape::Box,
            LIME,
            trim,
            lod,
        );
        self.part(
            edge,
            2.1 + open * 0.16,
            (-3.0, -0.4),
            (sill, spring + 0.1),
            Shape::Box,
            LIME,
            stone,
            lod,
        );
        let top = self.arch(at, open, (-2.6, -0.4), spring, stone, 7);
        let tall = (sill, sill + FLOOR_M * 10.0);
        self.part(
            at,
            open,
            (-2.95, -1.5),
            tall,
            Shape::Pane,
            Material::Glass,
            GLASS,
            lod,
        );
        // A bar across the window every fifth floor, and a light in the head of the arch.
        for f in [2.0f32, 5.0, 8.0] {
            let bar = sill + FLOOR_M * f;
            self.part(
                at,
                open - 1.6,
                (-1.6, -0.9),
                (bar - 0.45, bar + 0.45),
                Shape::Box,
                LIME,
                stone,
                9,
            );
        }
        self.put(
            at.at(0.0, -1.2).extend(spring + 1.3),
            at.rot() * Quat::from_rotation_y(PI * 0.25),
            Vec3::new(1.0, 0.25, 1.0),
            Shape::Box,
            Material::StormlightGlass,
            SPHERE,
            8,
        );
        // Frieze, gallery, cornice and coping.
        self.part(
            at,
            full,
            (-3.0, 0.3),
            (top - 0.1, z + 68.4),
            Shape::Box,
            LIME,
            trim,
            lod,
        );
        self.part(
            at,
            w,
            (-2.95, -1.6),
            (z + 68.4, z + 75.4),
            Shape::Pane,
            Material::Glass,
            GLASS,
            8,
        );
        for i in 0..3 {
            let place = at.moved((i as f32 - 1.0) * w / 3.0, 0.0);
            self.arch(place, w / 3.0, (-2.4, -0.2), z + 73.2, stone, 9);
            let post = place.moved(-w / 6.0, 0.0);
            self.part(
                post,
                0.8,
                (-2.4, -0.1),
                (z + 68.4, z + 73.3),
                Shape::Box,
                LIME,
                stone,
                9,
            );
        }
        self.part(
            at,
            full,
            (-3.0, 1.0),
            (z + 75.4, z + 77.6),
            Shape::Box,
            LIME,
            stone,
            lod,
        );
        self.part(
            at,
            full,
            (-3.0, 2.0),
            (z + 77.6, z + 79.4),
            Shape::Box,
            LIME,
            trim,
            lod,
        );
        self.part(
            at,
            full,
            (-3.0, 1.1),
            (z + 79.4, z + TIER_M),
            Shape::Box,
            LIME,
            stone,
            lod,
        );
        let rail = (z + TIER_M, z + TIER_M + 1.35);
        self.part(
            at,
            full,
            (0.45, 0.9),
            rail,
            Shape::Balustrade,
            LIME,
            trim,
            9,
        );
        self.part(
            edge,
            1.3,
            (0.1, 1.3),
            (rail.0, rail.1 + 0.35),
            Shape::Box,
            LIME,
            trim,
            9,
        );
    }

    fn walls(&mut self) {
        for (k, &(r, _)) in TIERS.iter().enumerate() {
            let z = k as f32 * TIER_M;
            let tone = 1.0 - 0.05 * (k % 2) as f32;
            for side in [-1.0f32, 1.0] {
                let line = Side::new(k, side);
                let from = if k == 0 { 12.0 } else { 0.0 };
                // The wings and the rock hide what lies behind them.
                let n = ((line.length() - from) / BAY_M).round();
                let w = (line.length() - from) / n;
                for i in 0..n as usize {
                    self.bay(line.at(from + (i as f32 + 0.5) * w), w, z, tone);
                }
                // The flat east, as far as it is over the wings and the ridges.
                let from = if k < WING_TIERS {
                    WING_Y.1
                } else {
                    ATRIUM_HALF_M
                };
                let wide = r - from;
                let n = (wide / BAY_M).round();
                for i in 0..n as usize {
                    let y = side * (from + wide * (i as f32 + 0.5) / n);
                    self.bay(Place::new(Vec2::new(0.0, y), Vec2::X), wide / n, z, tone);
                }
            }
        }
        // The wings.
        let (y0, y1) = WING_Y;
        let (mid, r) = ((y0 + y1) * 0.5, (y1 - y0) * 0.5);
        for k in 0..WING_TIERS {
            let z = k as f32 * TIER_M;
            let tone = 1.0 - 0.05 * (k % 2) as f32;
            for side in [-1.0f32, 1.0] {
                for i in 0..6 {
                    let a = -FRAC_PI_2 + PI * (i as f32 + 0.5) / 6.0;
                    let out = Vec2::from_angle(a);
                    let at = Place::new(Vec2::new(WING_X, side * mid) + out * r, out);
                    self.bay(at, PI * r / 6.0, z, tone);
                }
                for i in 0..2 {
                    let x = 11.0 + (WING_X - 11.0) * (i as f32 + 0.5) / 2.0;
                    for (y, out) in [(y0, -side), (y1, side)] {
                        let at = Place::new(Vec2::new(x, side * y), Vec2::Y * out);
                        self.bay(at, (WING_X - 11.0) / 2.0, z, tone);
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // The window in the east
    // -----------------------------------------------------------------------------------------

    /// Springing of the great arch.
    const SPRING_M: f32 = TIER_M * 8.0 + 46.0;

    fn window_glass(&mut self) {
        let at = Place::new(Vec2::ZERO, Vec2::X);
        for k in 0..9 {
            let z = (k as f32 * TIER_M).max(4.0);
            let top = ((k + 1) as f32 * TIER_M).min(Self::SPRING_M + 28.0);
            let m = Material::Glass;
            self.part(
                at,
                56.0,
                (0.6, 2.4),
                (z, top),
                Shape::Pane,
                m,
                [1.1, 1.25, 1.35],
                0,
            );
        }
    }

    fn window(&mut self) {
        let at = Place::new(Vec2::ZERO, Vec2::X);
        let spring = Self::SPRING_M;
        // Three orders of the frame, each set back behind the one before.
        for (half, depth, tint) in [
            (ATRIUM_HALF_M, (0.0, 9.5), TRIM),
            (31.0, (0.0, 6.8), STONE),
            (27.6, (0.0, 4.4), TRIM),
        ] {
            let inner = half * 0.84;
            for side in [-1.0f32, 1.0] {
                let jamb = at.moved(side * (half + inner) * 0.5, 0.0);
                for k in 0..9 {
                    let z0 = k as f32 * TIER_M - if k == 0 { 40.0 } else { 0.0 };
                    let z1 = ((k + 1) as f32 * TIER_M).min(spring + 0.2);
                    self.part(
                        jamb,
                        half - inner,
                        depth,
                        (z0, z1),
                        Shape::Box,
                        LIME,
                        tint,
                        4,
                    );
                }
            }
            self.arch(at, half * 2.0, depth, spring, tint, 4);
        }
        self.part(
            at,
            70.0,
            (0.0, 9.0),
            (-60.0, 4.4),
            Shape::Box,
            LIME,
            STONE,
            4,
        );
        self.part(
            at,
            72.0,
            (-3.0, 11.0),
            (spring + 35.0, spring + 38.5),
            Shape::Box,
            LIME,
            TRIM,
            5,
        );
        self.part(
            at,
            70.0,
            (-3.0, 8.0),
            (spring + 38.5, TIER_M * 9.0),
            Shape::Box,
            LIME,
            STONE,
            5,
        );
        // Tracery: uprights, bars across, and arches in the head.
        let bronze = Material::Bronze;
        for i in -3..=3 {
            let y = i as f32 * 6.9;
            let wide = if i % 3 == 0 { 0.9 } else { 0.5 };
            let top = spring + (23.0f32.powi(2) - y * y).max(0.0).sqrt();
            for k in 0..9 {
                let z = (
                    (k as f32 * TIER_M).max(4.0),
                    ((k + 1) as f32 * TIER_M).min(top),
                );
                self.part(
                    at.moved(y, 0.0),
                    wide,
                    (-0.6, 3.0),
                    z,
                    Shape::Box,
                    bronze,
                    BRONZE,
                    6,
                );
            }
        }
        let mut z = 4.0 + FLOOR_M * 3.0;
        let mut i = 0;
        while z < spring {
            let thick = if i % 6 == 5 { 1.1 } else { 0.32 };
            self.part(
                at,
                47.0,
                (-0.5, 2.8),
                (z - thick, z + thick),
                Shape::Box,
                bronze,
                BRONZE,
                6,
            );
            z += FLOOR_M * 3.0;
            i += 1;
        }
        for (r, wide) in [(16.0f32, 0.5f32), (9.0, 0.4)] {
            for i in 0..14 {
                let point = |i: usize| {
                    let (s, c) = (i as f32 / 14.0 * PI).sin_cos();
                    Vec3::new(2.4, c * r, spring + s * r)
                };
                self.beam(point(i), point(i + 1), Vec2::splat(wide), bronze, BRONZE, 6);
            }
        }
        // A smaller window under the crown.
        let z = TIER_M * 9.0;
        for side in [-1.0f32, 1.0] {
            let at = at.moved(side * 21.0, 0.0);
            self.part(
                at,
                28.0,
                (-3.0, 1.0),
                (z, z + TIER_M),
                Shape::Box,
                LIME,
                STONE,
                5,
            );
        }
        self.part(
            at,
            14.0,
            (-3.0, -1.0),
            (z, z + 62.0),
            Shape::Pane,
            Material::Glass,
            GLASS,
            5,
        );
        self.arch(at, 14.4, (-3.0, 1.0), z + 54.0, TRIM, 6);
        self.part(
            at,
            14.4,
            (-3.0, 1.0),
            (z + 61.2, z + TIER_M),
            Shape::Box,
            LIME,
            STONE,
            5,
        );
        self.part(
            at,
            72.0,
            (-3.0, 2.0),
            (z + 77.6, z + 79.4),
            Shape::Box,
            LIME,
            TRIM,
            5,
        );
        // Over the hall, the second tier has a window to the west.
        let at = Place::new(Vec2::new(-TIERS[1].1 - TIERS[1].0, 0.0), Vec2::NEG_X);
        let wide = HALL_HALF_M * 2.0;
        self.part(
            at,
            wide,
            (-3.0, 0.5),
            (TIER_M, TIER_M + 12.0),
            Shape::Box,
            LIME,
            STONE,
            5,
        );
        let z = (TIER_M + 12.0, TIER_M + 72.0);
        self.part(
            at,
            wide,
            (-3.0, -1.4),
            z,
            Shape::Pane,
            Material::Glass,
            GLASS,
            5,
        );
        let top = self.arch(at, wide, (-3.0, 1.2), TIER_M + 50.0, TRIM, 5);
        for side in [-1.0f32, 1.0] {
            let jamb = at.moved(side * HALL_HALF_M * 0.92, 0.0);
            let z = (TIER_M + 12.0, TIER_M + 50.1);
            self.part(
                jamb,
                HALL_HALF_M * 0.16,
                (-3.0, 1.2),
                z,
                Shape::Box,
                LIME,
                TRIM,
                5,
            );
        }
        for i in -2..=2 {
            let z = (TIER_M + 12.0, TIER_M + 66.0);
            self.part(
                at.moved(i as f32 * 6.0, 0.0),
                0.5,
                (-2.0, -0.8),
                z,
                Shape::Box,
                bronze,
                BRONZE,
                7,
            );
        }
        self.part(
            at,
            wide,
            (-3.0, 1.0),
            (top, TIER_M * 2.0),
            Shape::Box,
            LIME,
            STONE,
            5,
        );
    }

    // -----------------------------------------------------------------------------------------
    // The roofs of the tiers
    // -----------------------------------------------------------------------------------------

    fn terraces(&mut self) {
        const CROPS: [Tint; 6] = [
            [0.40, 0.50, 0.26],
            [0.28, 0.40, 0.22],
            [0.74, 0.62, 0.32],
            [0.50, 0.56, 0.30],
            [0.56, 0.38, 0.26],
            [0.82, 0.74, 0.46],
        ];
        for k in 0..TIERS.len() - 1 {
            let z = (k + 1) as f32 * TIER_M;
            for side in [-1.0f32, 1.0] {
                let (outer, inner) = (Side::new(k, side), Side::new(k + 1, side));
                let step = 23.0;
                let n = (outer.length() / step).floor() as usize;
                for i in 0..n {
                    let t = (i as f32 + 0.5) / n as f32;
                    let rim = outer.at(t * outer.length());
                    let wall = inner.at(t * inner.length()).p;
                    // Straight in from the rim to the wall of the next tier.
                    let deep = (rim.p - wall).dot(rim.out).max(0.0);
                    let (from, to) = (-3.6f32, -deep + 5.0);
                    if from - to < 6.0 {
                        continue;
                    }
                    let roll = dice(t * 900.0, z + side, 1);
                    if (i + k * 3) % 7 == 3 && deep > 17.0 {
                        self.pavilion(
                            rim.at(0.0, (from + to) * 0.5),
                            z,
                            (deep * 0.14).clamp(2.6, 5.4),
                        );
                        continue;
                    }
                    let rows = ((from - to) / 17.0).ceil();
                    let wide = outer.length() / n as f32 - 3.4;
                    for j in 0..rows as usize {
                        let at = |j: usize| from + (to - from) * j as f32 / rows;
                        let (a, b) = (at(j) - 0.8, at(j + 1) + 0.8);
                        // The plots get narrower inwards.
                        let share = 1.0 + (a + b) * 0.5 / outer.r * 0.9;
                        let w = wide * share.max(0.5);
                        let crop = CROPS
                            [(roll * 6.0) as usize % 6 * (j % 2) + (j + i) % 3 * ((j + 1) % 2)];
                        let tone = 0.85 + 0.3 * dice(i as f32, j as f32 + z, 2);
                        self.part(
                            rim,
                            w,
                            (b - 0.4, a + 0.4),
                            (z, z + 0.45),
                            Shape::Box,
                            LIME,
                            TRIM,
                            9,
                        );
                        let bed = (z, z + 0.75);
                        self.part(
                            rim,
                            w - 0.8,
                            (b, a),
                            bed,
                            Shape::Box,
                            Material::Crop,
                            scaled(crop, tone),
                            7,
                        );
                    }
                }
            }
        }
        // The crown: a dial in the middle, and small houses over the stairs.
        let z = TIER_M * 10.0;
        let c = Vec2::new(-TIERS[9].1, 0.0);
        self.disc(c, 26.0, (z, z + 0.5), LIME, TRIM, 7);
        self.disc(
            c,
            22.0,
            (z, z + 0.7),
            Material::DarkAshlar,
            [0.9, 0.95, 1.0],
            8,
        );
        self.disc(c, 9.0, (z, z + 0.95), Material::Bronze, BRONZE, 8);
        for i in 0..10 {
            let a = i as f32 / 10.0 * TAU;
            let ray = Place::new(c + Vec2::from_angle(a) * 15.5, Vec2::from_angle(a));
            self.part(
                ray,
                0.9,
                (-5.5, 5.5),
                (z, z + 0.85),
                Shape::Box,
                LIME,
                TRIM,
                9,
            );
        }
        for a in [0.65f32, 2.4, -2.4, -0.65] {
            self.pavilion(c + Vec2::from_angle(a) * 41.0, z, 4.6);
        }
    }

    /// Round open house with a dome.
    fn pavilion(&mut self, c: Vec2, z: f32, r: f32) {
        self.column(c, (z, z + 0.5), (r * 1.3, r * 1.25), LIME, TRIM, 8);
        let high = r * 1.25;
        for i in 0..6 {
            let p = c + Vec2::from_angle(i as f32 / 6.0 * TAU + 0.3) * r;
            self.column(
                p,
                (z + 0.5, z + 0.5 + high),
                (r * 0.09, r * 0.075),
                LIME,
                TRIM,
                9,
            );
        }
        let top = z + 0.5 + high;
        self.column(
            c,
            (top, top + r * 0.22),
            (r * 1.18, r * 1.18),
            LIME,
            TRIM,
            8,
        );
        self.dome(c, top + r * 0.22, r * 1.05, r * 0.85, TEAL, 8);
        let tip = top + r * 1.0;
        self.column(
            c,
            (tip, tip + r * 0.5),
            (r * 0.06, 0.02),
            Material::Bronze,
            BRONZE,
            10,
        );
    }

    // -----------------------------------------------------------------------------------------
    // Buttresses, and the gate in the west
    // -----------------------------------------------------------------------------------------

    fn buttresses(&mut self) {
        let deck = 108.0;
        for side in [-1.0f32, 1.0] {
            let line = Side::new(0, side);
            for i in 0..5 {
                let at = line.curve((13.0 + 17.5 * i as f32).to_radians());
                let (from, to) = (24.0, 46.0);
                let part = |s: &mut Self, w, d, z, m, t, lod| {
                    s.part(at, w, d, z, Shape::Box, m, t, lod);
                };
                part(
                    self,
                    20.0,
                    (from - 2.0, to + 2.0),
                    (-4.0, 6.0),
                    LIME,
                    TRIM,
                    5,
                );
                part(self, 16.0, (from, to), (6.0, 46.0), LIME, STONE, 5);
                part(
                    self,
                    17.4,
                    (from - 0.7, to + 0.7),
                    (46.0, 48.0),
                    LIME,
                    TRIM,
                    6,
                );
                part(self, 14.0, (from, to - 2.5), (48.0, 92.0), LIME, STONE, 5);
                part(
                    self,
                    15.4,
                    (from - 0.7, to - 1.8),
                    (92.0, 94.0),
                    LIME,
                    TRIM,
                    6,
                );
                part(
                    self,
                    12.0,
                    (from, to - 5.0),
                    (94.0, deck + 6.0),
                    LIME,
                    STONE,
                    5,
                );
                part(
                    self,
                    13.6,
                    (from - 0.8, to - 4.2),
                    (deck + 6.0, deck + 7.6),
                    LIME,
                    TRIM,
                    6,
                );
                let hat = Vec3::new((to - 5.0 - from) * 0.5, 6.0, 6.0);
                let c = at.at(0.0, (from + to - 5.0) * 0.5).extend(deck + 13.6);
                let turned = at.rot() * Quat::from_rotation_z(FRAC_PI_2);
                self.put(c, turned, hat, Shape::HipRoof, Material::StormRoof, TEAL, 6);
                // Tall niches with a light on the outer face.
                self.part(
                    at.moved(0.0, to),
                    6.0,
                    (-0.4, 0.25),
                    (10.0, 38.0),
                    Shape::Box,
                    Material::Glass,
                    GLASS,
                    7,
                );
                self.arch(at.moved(0.0, to), 7.2, (-0.3, 0.7), 35.0, TRIM, 7);
                // Arches to the wall of the first tier, and over its roof to the second.
                let second = Side::new(1, side);
                let next = (0..=64)
                    .map(|i| second.curve(i as f32 / 64.0 * FRAC_PI_2).p)
                    .min_by(|a, b| {
                        let d = |p: Vec2| (p - at.p).dot(at.along()).abs();
                        d(*a).total_cmp(&d(*b))
                    })
                    .unwrap();
                let back = (next - at.p).dot(at.out);
                let across = |s: &mut Self, a: f32, b: f32, tint| {
                    let place = Place::new(at.at(0.0, (a + b) * 0.5), at.along());
                    s.arch(place, b - a, (-3.4, 3.4), deck - (b - a) * 0.5, tint, 5);
                };
                across(self, -1.0, from + 0.5, STONE);
                self.part(
                    at,
                    6.8,
                    (-3.4, -0.6),
                    (TIER_M, deck - 12.5),
                    Shape::Box,
                    LIME,
                    STONE,
                    6,
                );
                across(self, back - 0.5, -0.8, STONE);
                part(self, 8.4, (back, from), (deck, deck + 1.6), LIME, TRIM, 5);
                // Water for the fields runs along the top.
                for y in [-3.6f32, 3.6] {
                    let kerb = at.moved(y, 0.0);
                    self.part(
                        kerb,
                        0.9,
                        (back, from),
                        (deck + 1.6, deck + 2.6),
                        Shape::Box,
                        LIME,
                        STONE,
                        8,
                    );
                }
                part(
                    self,
                    6.4,
                    (back, from),
                    (deck + 1.6, deck + 1.9),
                    Material::Glass,
                    WATER,
                    8,
                );
            }
        }
    }

    fn gate(&mut self) {
        let at = Place::new(Vec2::new(-TIERS[0].0 - TIERS[0].1, 0.0), Vec2::NEG_X);
        // Two towers and a round arch over the whole height of the tier.
        for side in [-1.0f32, 1.0] {
            let tower = at.moved(side * 29.5, 0.0);
            self.part(
                tower,
                13.4,
                (-6.0, 19.0),
                (-3.0, 5.0),
                Shape::Box,
                LIME,
                TRIM,
                5,
            );
            self.part(
                tower,
                12.0,
                (-6.0, 17.5),
                (5.0, 86.0),
                Shape::Box,
                LIME,
                STONE,
                5,
            );
            for z in [30.0, 58.0, 84.0] {
                self.part(
                    tower,
                    13.0,
                    (-6.0, 18.2),
                    (z, z + 2.0),
                    Shape::Box,
                    LIME,
                    TRIM,
                    6,
                );
            }
            let hat = Vec3::new(6.4, 9.4, 7.5);
            let c = tower.at(0.0, 9.0).extend(93.5);
            self.put(
                c,
                at.rot(),
                hat,
                Shape::HipRoof,
                Material::StormRoof,
                TEAL,
                5,
            );
            for z in [9.0, 36.0, 64.0] {
                let face = tower.moved(0.0, 17.5);
                self.part(
                    face,
                    4.6,
                    (-0.3, 0.2),
                    (z, z + 15.0),
                    Shape::Box,
                    Material::Glass,
                    GLASS,
                    7,
                );
                self.arch(face, 5.6, (-0.3, 0.6), z + 13.0, TRIM, 8);
            }
            let jamb = at.moved(side * 22.2, 0.0);
            self.part(
                jamb,
                3.8,
                (-4.0, 13.5),
                (0.0, 58.1),
                Shape::Box,
                LIME,
                TRIM,
                5,
            );
            let jamb = at.moved(side * 18.6, 0.0);
            self.part(
                jamb,
                3.6,
                (-4.0, 8.0),
                (0.0, 30.1),
                Shape::Box,
                LIME,
                STONE,
                5,
            );
        }
        self.arch(at, 48.0, (-4.0, 13.5), 58.0, TRIM, 5);
        self.part(
            at,
            48.0,
            (-4.0, 13.0),
            (81.9, 86.0),
            Shape::Box,
            LIME,
            STONE,
            5,
        );
        self.part(
            at,
            46.4,
            (-4.0, 14.5),
            (86.0, 88.0),
            Shape::Box,
            LIME,
            TRIM,
            6,
        );
        // The way in, and over it two round windows.
        let top = self.arch(at, 40.8, (-4.0, 8.0), 30.0, STONE, 5);
        self.arch(at, 34.4, (-4.0, 6.0), 30.0, TRIM, 6);
        for side in [-1.0f32, 1.0] {
            let jamb = at.moved(side * 15.8, 0.0);
            self.part(
                jamb,
                2.8,
                (-4.0, 6.0),
                (0.0, 30.1),
                Shape::Box,
                LIME,
                TRIM,
                6,
            );
        }
        self.part(
            at,
            41.0,
            (-4.0, 9.0),
            (top, top + 1.8),
            Shape::Box,
            LIME,
            TRIM,
            6,
        );
        self.part(
            at,
            41.0,
            (-3.0, 3.0),
            (top, 79.0),
            Shape::Pane,
            Material::Glass,
            GLASS,
            5,
        );
        for i in -3..=3 {
            let bar = at.moved(i as f32 * 5.6, 0.0);
            self.part(
                bar,
                0.45,
                (3.0, 3.8),
                (top, 80.0),
                Shape::Box,
                Material::Bronze,
                BRONZE,
                7,
            );
        }
        for (z, r) in [(68.2f32, 8.6f32), (55.8, 3.6)] {
            self.rose(at.at(0.0, 4.6).extend(z), at, r);
        }
        // Steps up to it.
        for i in 0..5 {
            let d = i as f32 * 2.6;
            let z = 0.95 - i as f32 * 0.19;
            self.part(
                at,
                44.0 + d * 2.0,
                (-4.0, 20.0 + d),
                (-1.0, z),
                Shape::Box,
                LIME,
                TRIM,
                8,
            );
        }
    }

    /// Round window with ten petals.
    fn rose(&mut self, c: Vec3, at: Place, r: f32) {
        let lie = at.rot() * Quat::from_rotation_x(FRAC_PI_2);
        let mut disc = |c: Vec3, r: f32, half: f32, m, tint, lod| {
            self.put(c, lie, Vec3::new(r, r, half), Shape::Cylinder, m, tint, lod);
        };
        let out = at.out.extend(0.0);
        disc(c, r, 1.0, LIME, TRIM, 6);
        disc(c + out * 0.7, r * 0.86, 0.5, Material::Bronze, BRONZE, 7);
        for i in 0..10 {
            let (s, co) = (i as f32 / 10.0 * TAU).sin_cos();
            let p = c + (at.along() * co).extend(s) * r * 0.62 + out * 1.0;
            disc(p, r * 0.17, 0.4, Material::StormlightGlass, SPHERE, 8);
        }
        disc(c + out, r * 0.30, 0.5, Material::StormlightGlass, SPHERE, 7);
    }

    // -----------------------------------------------------------------------------------------
    // Inside
    // -----------------------------------------------------------------------------------------

    /// Galleries on a wall: doors and windows, a floor on brackets and its railing.
    fn galleries(&mut self, at: Place, wide: f32, floors: std::ops::Range<usize>) {
        let warm = [1.0, 0.94, 0.86];
        for i in floors {
            let z = i as f32 * GALLERY_M;
            let tone = 0.94 + 0.12 * dice(at.p.x + at.p.y * 3.0, i as f32, 3);
            let rows = (z, z + GALLERY_M);
            self.part(
                at,
                wide,
                (-2.6, 0.0),
                rows,
                Shape::Box,
                Material::Cloister,
                scaled(warm, tone),
                7,
            );
            if i > 0 {
                self.part(
                    at,
                    wide + 0.02,
                    (-1.0, 3.2),
                    (z - 0.7, z),
                    Shape::Box,
                    LIME,
                    WARM,
                    7,
                );
                let rail = (z, z + 1.2);
                self.part(
                    at,
                    wide,
                    (2.75, 3.05),
                    rail,
                    Shape::Balustrade,
                    Material::Bronze,
                    BRONZE,
                    10,
                );
            }
            let edge = at.moved(-wide * 0.5, 0.0);
            self.part(edge, 1.1, (-1.0, 1.0), rows, Shape::Box, LIME, WARM, 8);
            if (i as i32 * 7 + (at.p.x * 0.11) as i32).rem_euclid(3) == 0 {
                let c = at.at(0.0, 1.0).extend(z + 3.6);
                let half = Vec3::new(0.22, 0.22, 0.4);
                self.put(
                    c,
                    at.rot(),
                    half,
                    Shape::Rock,
                    Material::StormlightGlass,
                    LAMP,
                    10,
                );
            }
        }
    }

    fn inside(&mut self) {
        let west = -TIERS[0].0 - TIERS[0].1 + 4.0;
        let second = -TIERS[1].0 - TIERS[1].1 + 3.0;
        let per_tier = 9;
        const SEGMENT_M: f32 = 15.6;
        for side in [-1.0f32, 1.0] {
            for (from, to, high) in [
                (west, second, per_tier),
                (second, ATRIUM_WEST_X, per_tier * 2),
            ] {
                let n = ((to - from) / SEGMENT_M).round();
                let w = (to - from) / n;
                for i in 0..n as usize {
                    let x = from + w * (i as f32 + 0.5);
                    let at = Place::new(Vec2::new(x, side * HALL_HALF_M), Vec2::NEG_Y * side);
                    self.galleries(at, w, 0..high);
                    self.lamp(Vec2::new(x, side * 15.5), 0.1, 4.2, LAMP);
                }
            }
            let n = 4;
            for i in 0..n {
                let w = -ATRIUM_WEST_X / n as f32;
                let x = ATRIUM_WEST_X + w * (i as f32 + 0.5);
                let at = Place::new(Vec2::new(x, side * ATRIUM_HALF_M), Vec2::NEG_Y * side);
                self.galleries(at, w, 0..per_tier * ATRIUM_TIERS);
            }
            // Beside the end of the hall.
            let wide = ATRIUM_HALF_M - HALL_HALF_M;
            let y = side * (HALL_HALF_M + wide * 0.5);
            let at = Place::new(Vec2::new(ATRIUM_WEST_X, y), Vec2::X);
            self.galleries(at, wide, 0..per_tier * 2);
        }
        for i in 0..5 {
            let w = ATRIUM_HALF_M * 2.0 / 5.0;
            let y = -ATRIUM_HALF_M + w * (i as f32 + 0.5);
            let at = Place::new(Vec2::new(ATRIUM_WEST_X, y), Vec2::X);
            self.galleries(at, w, per_tier * 2..per_tier * ATRIUM_TIERS);
        }
        // Floor: a light way between dark bands.
        let n = 28;
        for i in 0..n {
            let w = -west / n as f32;
            let x = west + w * i as f32;
            let tone = if i % 2 == 0 { 1.0 } else { 0.93 };
            let span = |a: f32, b: f32, z: f32| (Vec3::new(x, a, -0.5), Vec3::new(x + w, b, z));
            let (a, b) = span(-22.0, 22.0, 0.05);
            self.slab(a, b, LIME, scaled([0.86, 0.80, 0.72], tone), 8);
            let (a, b) = span(-7.5, 7.5, 0.09);
            self.slab(a, b, LIME, scaled(WARM, tone), 8);
            for side in [-1.0f32, 1.0] {
                let (a, b) = span(side * 7.5, side * 9.0, 0.10);
                self.slab(a, b, Material::DarkAshlar, [0.60, 0.72, 0.82], 9);
            }
        }
        // Ribs under the roof, and bridges from side to side.
        let wide = HALL_HALF_M * 2.0;
        for i in 0..14 {
            let x = west + 14.0 + i as f32 * 29.0;
            let top = if x < second { TIER_M } else { TIER_M * 2.0 } - 0.8;
            if x > ATRIUM_WEST_X {
                break;
            }
            let at = Place::new(Vec2::new(x, 0.0), Vec2::NEG_X);
            self.arch(at, wide, (-1.1, 1.1), top - wide * 0.5, WARM, 7);
        }
        for (i, floor) in [3usize, 6, 9, 4, 12, 7, 15, 5, 10, 14, 6, 11]
            .into_iter()
            .enumerate()
        {
            let x = second + 14.0 + i as f32 * 28.4;
            self.bridge(x, HALL_HALF_M, floor as f32 * GALLERY_M);
        }
        for (x, floor) in [(-48.0, 18), (-48.0, 30), (-48.0, 42), (-48.0, 54)] {
            self.bridge(x, ATRIUM_HALF_M, floor as f32 * GALLERY_M);
        }
        // Two lifts at the window, each a cage on rails.
        let high = GALLERY_M * 62.0;
        for (side, up) in [(-1.0f32, 0.18f32), (1.0, 0.61)] {
            let c = Vec2::new(-9.0, side * 27.0);
            for (dx, dy) in [(-3.0, -3.0), (3.0, -3.0), (-3.0, 3.0), (3.0, 3.0)] {
                let p = c + Vec2::new(dx, dy);
                for k in 0..7 {
                    let z = (k as f32 / 7.0 * high, (k + 1) as f32 / 7.0 * high);
                    self.column(p, z, (0.3, 0.3), Material::Bronze, BRONZE, 7);
                }
            }
            let mut z = GALLERY_M * 2.0;
            while z <= high {
                let half = Vec3::new(3.3, 3.3, 0.18);
                self.put(
                    c.extend(z),
                    Quat::IDENTITY,
                    half,
                    Shape::Box,
                    Material::Bronze,
                    BRONZE,
                    9,
                );
                z += GALLERY_M * 2.0;
            }
            let car = (up * high / GALLERY_M).round() * GALLERY_M;
            let half = Vec3::new(2.6, 2.6, 0.35);
            for z in [car, car + 5.0] {
                self.put(c.extend(z), Quat::IDENTITY, half, Shape::Box, LIME, WARM, 8);
            }
            let half = Vec3::new(2.4, 2.4, 2.2);
            let m = Material::Glass;
            self.put(
                c.extend(car + 2.6),
                Quat::IDENTITY,
                half,
                Shape::Box,
                m,
                GLASS,
                8,
            );
        }
        // A basin under the window.
        let c = Vec2::new(-26.0, 0.0);
        self.disc(c, 15.0, (0.0, 0.9), LIME, WARM, 8);
        self.disc(c, 14.0, (0.0, 1.0), Material::Glass, WATER, 8);
        self.column(c, (0.0, 4.0), (1.6, 1.1), LIME, WARM, 9);
        self.disc(c, 4.4, (4.0, 4.6), LIME, WARM, 9);
        self.column(c, (4.6, 8.0), (0.6, 0.4), Material::Bronze, BRONZE, 9);
        self.lamp(c, 7.0, 1.2, SPHERE);
    }

    fn bridge(&mut self, x: f32, half: f32, z: f32) {
        let end = half - 3.0;
        self.slab(
            Vec3::new(x - 2.4, -end, z - 1.1),
            Vec3::new(x + 2.4, end, z),
            LIME,
            WARM,
            7,
        );
        let n = (end * 2.0 / 13.0).round();
        for side in [-1.0f32, 1.0] {
            for i in 0..n as usize {
                let y = -end + end * 2.0 * (i as f32 + 0.5) / n;
                let at = Place::new(Vec2::new(x + side * 2.2, y), Vec2::X * side);
                let rail = (z, z + 1.2);
                self.part(
                    at,
                    end * 2.0 / n,
                    (-0.15, 0.15),
                    rail,
                    Shape::Balustrade,
                    Material::Bronze,
                    BRONZE,
                    9,
                );
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // The plaza
    // -----------------------------------------------------------------------------------------

    fn platform(&self, i: usize) -> Vec2 {
        oathgate(i)
    }

    fn plaza(&mut self) {
        let dark = Material::DarkAshlar;
        let slate = [0.62, 0.72, 0.80];
        // Paving in broad fields, over the cobbles.
        for i in 0..10 {
            let c = self.platform(i);
            let to = Place::new(c, RING_C - c);
            self.disc(c, PLATFORM_M + 4.0, (-1.0, 0.35), LIME, SHADE, 6);
            self.disc(c, PLATFORM_M, (-1.0, 3.2), LIME, SHADE, 4);
            self.disc(c, PLATFORM_M - 3.0, (0.0, 3.32), dark, slate, 6);
            self.disc(c, PLATFORM_M - 6.5, (0.0, 3.44), LIME, STONE, 6);
            self.disc(c, 24.0, (0.0, 3.56), dark, slate, 7);
            self.disc(c, 21.5, (0.0, 3.68), LIME, TRIM, 7);
            // The control building.
            self.column(c, (3.0, 4.4), (10.5, 10.0), LIME, TRIM, 6);
            self.column(c, (4.4, 12.0), (7.4, 7.4), LIME, STONE, 6);
            self.column(c, (12.0, 13.2), (8.4, 8.4), LIME, TRIM, 6);
            self.dome(c, 13.2, 7.6, 5.6, TEAL, 5);
            self.column(c, (18.4, 21.0), (0.5, 0.08), Material::Bronze, BRONZE, 8);
            for j in 0..10 {
                let a = to.out.y.atan2(to.out.x) + (j as f32 + 0.5) / 10.0 * TAU;
                let out = Vec2::from_angle(a);
                self.column(c + out * 8.6, (4.4, 12.0), (0.55, 0.46), LIME, TRIM, 9);
                self.lamp(c + out * 38.0, 3.4, 4.6, SPHERE);
                let ray = Place::new(c + out * 36.0, out);
                self.part(
                    ray,
                    1.2,
                    (-11.0, 11.0),
                    (3.0, 3.58),
                    Shape::Box,
                    dark,
                    slate,
                    9,
                );
            }
            let door = to.moved(0.0, 7.3);
            self.part(
                door,
                3.0,
                (-0.6, 0.3),
                (4.4, 9.4),
                Shape::Box,
                Material::Bronze,
                scaled(BRONZE, 0.6),
                9,
            );
            // A ramp down to the middle of the plaza.
            let a = to.at(0.0, PLATFORM_M - 1.0).extend(2.2);
            let b = to.at(0.0, PLATFORM_M + 21.0).extend(-0.95);
            self.beam(a, b, Vec2::new(6.0, 1.0), LIME, STONE, 6);
            // The way from there.
            let from = c + to.out * (PLATFORM_M + 18.0);
            let way = RING_C + (c - RING_C).normalize() * 92.0;
            let n = (from.distance(way) / 14.0).ceil();
            for j in 0..n as usize {
                let len = from.distance(way) / n;
                let at = to.moved(0.0, PLATFORM_M + 18.0 + len * (j as f32 + 0.5));
                let along = Place::new(at.p, at.along());
                self.part(
                    along,
                    len,
                    (-7.0, 7.0),
                    (-0.5, 0.16),
                    Shape::Box,
                    dark,
                    slate,
                    8,
                );
                let tone = if j % 2 == 0 { 1.0 } else { 0.93 };
                self.part(
                    along,
                    len,
                    (-5.6, 5.6),
                    (-0.5, 0.22),
                    Shape::Box,
                    LIME,
                    scaled(TRIM, tone),
                    7,
                );
            }
        }
        // A round way from platform to platform.
        let n = 104;
        for i in 0..n {
            let point = |k: usize| RING_C + Vec2::from_angle(k as f32 / n as f32 * TAU) * RING;
            let (a, b) = (point(i), point(i + 1));
            let c = (a + b) * 0.5;
            if (0..10).any(|k| c.distance(self.platform(k)) < PLATFORM_M + 3.0) {
                continue;
            }
            let at = Place::new(c, (a - b).perp());
            let len = a.distance(b) + 0.4;
            self.part(
                at,
                len,
                (-6.0, 6.0),
                (-0.5, 0.14),
                Shape::Box,
                dark,
                slate,
                8,
            );
            let tone = if i % 2 == 0 { 1.0 } else { 0.93 };
            self.part(
                at,
                len,
                (-4.8, 4.8),
                (-0.5, 0.18),
                Shape::Box,
                LIME,
                scaled(STONE, tone),
                7,
            );
        }
        // The rosette with a field for each order.
        const ORDERS: [Tint; 10] = [
            [0.16, 0.30, 0.62],
            [0.42, 0.42, 0.46],
            [0.62, 0.16, 0.12],
            [0.90, 0.90, 0.88],
            [0.14, 0.40, 0.22],
            [0.46, 0.18, 0.44],
            [0.40, 0.30, 0.66],
            [0.36, 0.62, 0.72],
            [0.72, 0.40, 0.16],
            [0.76, 0.60, 0.22],
        ];
        for (r, m, tint, z) in [
            (92.0, dark, slate, 0.26),
            (89.0, LIME, STONE, 0.32),
            (58.0, dark, slate, 0.38),
            (56.0, LIME, SHADE, 0.44),
            (24.0, dark, slate, 0.50),
            (22.0, LIME, TRIM, 0.56),
            (8.0, Material::Bronze, BRONZE, 0.66),
        ] {
            self.disc(RING_C, r, (-0.5, z), m, tint, 6);
        }
        for (i, tint) in ORDERS.into_iter().enumerate() {
            let out = Vec2::from_angle((18.0 + 36.0 * i as f32).to_radians());
            let c = RING_C + out * 40.0;
            self.disc(c, 9.6, (0.0, 0.52), dark, slate, 8);
            self.disc(c, 8.8, (0.0, 0.60), Material::CremStone, tint, 8);
            let ray = Place::new(RING_C + out * 73.0, out);
            self.part(
                ray,
                3.0,
                (-14.0, 14.0),
                (0.0, 0.42),
                Shape::Box,
                Material::CremStone,
                tint,
                8,
            );
            let between = Vec2::from_angle((36.0 * i as f32).to_radians());
            let petal = Place::new(RING_C + between * 73.0, between);
            let turned = petal.rot() * Quat::from_rotation_z(PI * 0.25);
            let c = petal.p.extend(0.2);
            self.put(
                c,
                turned,
                Vec3::new(7.0, 7.0, 0.22),
                Shape::Box,
                dark,
                slate,
                8,
            );
            self.lamp(RING_C + between * 96.0, 0.0, 6.0, SPHERE);
        }
        // The broad way to the gate.
        let (from, to) = (RING_C.x + 90.0, -TIERS[0].0 - TIERS[0].1 - 30.0);
        let n = 22;
        for i in 0..n {
            let w = (to - from) / n as f32;
            let x = from + w * i as f32;
            let tone = if i % 2 == 0 { 1.0 } else { 0.93 };
            let a = Vec3::new(x, -17.0, -0.5);
            self.slab(a, Vec3::new(x + w, 17.0, 0.12), dark, slate, 7);
            for (y0, y1) in [(-15.0, -5.2), (-4.4, 4.4), (5.2, 15.0)] {
                let a = Vec3::new(x + 0.4, y0, -0.5);
                self.slab(
                    a,
                    Vec3::new(x + w - 0.4, y1, 0.2),
                    LIME,
                    scaled(TRIM, tone),
                    7,
                );
            }
            if i % 2 == 0 {
                for side in [-1.0f32, 1.0] {
                    self.lamp(Vec2::new(x, side * 19.5), 0.0, 6.0, SPHERE);
                }
            }
        }
        self.market();
        self.rim();
    }

    /// Stalls between the ring and the tower.
    fn market(&mut self) {
        const CLOTHS: [Tint; 6] = [
            [0.66, 0.22, 0.16],
            [0.20, 0.36, 0.60],
            [0.84, 0.66, 0.30],
            [0.86, 0.82, 0.72],
            [0.28, 0.48, 0.34],
            [0.52, 0.30, 0.52],
        ];
        for side in [-1.0f32, 1.0] {
            for row in 0..5 {
                for i in 0..13 {
                    let p = Vec2::new(-612.0 + i as f32 * 8.4, side * (262.0 + row as f32 * 13.0));
                    let roll = dice(p.x, p.y, 7);
                    if roll < 0.2 || shelf(p) > -14.0 || p.distance(self.platform(1)) < 74.0 {
                        continue;
                    }
                    let near = (0..10).any(|k| p.distance(self.platform(k)) < PLATFORM_M + 14.0);
                    let wall = p.distance(Vec2::new(-TIERS[0].1, 0.0)) < TIERS[0].0 + 54.0;
                    if near || wall {
                        continue;
                    }
                    let out = Vec2::Y * if row % 2 == 0 { 1.0 } else { -1.0 };
                    let at = Place::new(p, out);
                    let cloth = CLOTHS[(roll * 60.0) as usize % 6];
                    let canvas = Material::Canvas;
                    let wood = Material::Timber;
                    self.part(
                        at,
                        6.4,
                        (-2.4, 2.4),
                        (2.6, 4.2),
                        Shape::HipRoof,
                        canvas,
                        cloth,
                        8,
                    );
                    self.part(
                        at,
                        5.4,
                        (1.0, 1.9),
                        (0.0, 1.0),
                        Shape::Box,
                        wood,
                        [0.9; 3],
                        10,
                    );
                    for (x, y) in [(-2.9, -2.0), (2.9, -2.0), (-2.9, 2.0), (2.9, 2.0)] {
                        self.column(at.at(x, y), (0.0, 2.7), (0.09, 0.09), wood, [0.7; 3], 10);
                    }
                    if roll > 0.5 {
                        let c = at.at(1.4, -0.9).extend(0.45);
                        let half = Vec3::new(0.7, 0.5, 0.45);
                        self.put(c, at.rot(), half, Shape::Box, wood, [1.0, 0.86, 0.66], 11);
                    }
                }
            }
        }
    }

    /// Wall and railing at the edge of the shelf.
    fn rim(&mut self) {
        const STEP_M: f32 = 11.6;
        for side in [-1.0f32, 1.0] {
            let mut line = Vec::new();
            // From the western end along the plaza, then round the tower.
            let arc = PLAZA_HALF_M * FRAC_PI_2;
            let straight = -420.0 - PLAZA_END_X;
            let n = ((arc + straight) / STEP_M).round();
            for i in 0..=n as usize {
                let s = (arc + straight) * i as f32 / n;
                line.push(if s < arc {
                    let (sin, cos) = (s / PLAZA_HALF_M).sin_cos();
                    Vec2::new(PLAZA_END_X - cos * PLAZA_HALF_M, side * sin * PLAZA_HALF_M)
                } else {
                    Vec2::new(PLAZA_END_X + s - arc, side * PLAZA_HALF_M)
                });
            }
            let (c, r) = (Vec2::new(-TIERS[0].1, 0.0), 478.0);
            let first = (PLAZA_HALF_M / r).asin();
            for i in 1..=30 {
                let a = first + (1.40 - first) * i as f32 / 30.0;
                line.push(c + Vec2::new(-a.cos(), side * a.sin()) * r);
            }
            for (i, w) in line.windows(2).enumerate() {
                let out = (w[1] - w[0]).perp() * side;
                let at = Place::new((w[0] + w[1]) * 0.5, -out);
                let wide = w[0].distance(w[1]) + 0.15;
                self.part(
                    at,
                    wide,
                    (-2.4, 0.8),
                    (-26.0, 0.3),
                    Shape::Box,
                    LIME,
                    SHADE,
                    5,
                );
                self.part(at, wide, (-2.8, 1.2), (0.3, 0.8), Shape::Box, LIME, TRIM, 7);
                self.part(
                    at,
                    wide,
                    (-0.4, 0.1),
                    (0.8, 2.2),
                    Shape::Balustrade,
                    LIME,
                    TRIM,
                    9,
                );
                if i % 4 == 0 {
                    self.part(at, 2.2, (-1.4, 1.0), (0.8, 2.9), Shape::Box, LIME, TRIM, 8);
                    self.lamp(at.at(0.0, -0.2), 2.9, 3.2, SPHERE);
                }
            }
        }
    }
}

/// The great masses of the tower, drawn from any distance. Relative to the middle of the plaza level.
pub(crate) fn masses() -> Vec<Solid> {
    let mut works = Works::default();
    works.masses();
    works.solids
}

/// Everything else.
fn details() -> &'static [Solid] {
    static BUILT: OnceLock<Vec<Solid>> = OnceLock::new();
    BUILT.get_or_init(|| {
        let mut works = Works::default();
        works.walls();
        works.window();
        works.terraces();
        works.buttresses();
        works.gate();
        works.inside();
        works.plaza();
        works.solids
    })
}

/// A part of the tower in another state than awake, if it is there at all. Windows and walls with a
/// tint below about a half are not lit.
pub fn dressed(s: &Solid, state: Tower) -> Option<Solid> {
    let mut s = *s;
    let mul = |t: Tint, k: Tint| [t[0] * k[0], t[1] * k[1], t[2] * k[2]];
    let empty = state == Tower::Dormant;
    match s.material {
        _ if state == Tower::Awake => {}
        Material::StormlightGlass => match state {
            Tower::Waking => {}
            Tower::Held => s.tint = [0.55, 0.22, 1.0],
            // People bring their own spheres to the lamps.
            Tower::Settled if s.shape == Shape::Rock => s.tint = LAMP,
            _ => (s.material, s.tint) = (Material::DarkAshlar, [0.40, 0.50, 0.58]),
        },
        Material::Glass if s.tint == WATER && state != Tower::Waking => {
            (s.material, s.tint) = (LIME, scaled(SHADE, 0.7))
        }
        Material::Glass | Material::Cloister => {
            s.tint = match state {
                Tower::Held => mul(s.tint, [0.62, 0.42, 1.18]),
                Tower::Waking => [0.62, 1.60, 1.44],
                Tower::Settled => mul(s.tint, [0.92, 0.90, 0.88]),
                _ => scaled(s.tint, 0.38),
            }
        }
        Material::Crop if state != Tower::Waking => {
            (s.material, s.tint) = (Material::FieldStone, [0.50, 0.42, 0.34])
        }
        Material::Canvas | Material::Timber if state != Tower::Settled => return None,
        _ if s.tint[0] > 1.3 && empty => s.tint = scaled(SHADE, 0.62),
        _ => {}
    }
    Some(s)
}

pub(crate) fn emit(world: &WorldPack, node: EmitArea, out: &mut Vec<Solid>) {
    let to_node = CENTER - node.origin_m();
    let reach = 1_500.0;
    if to_node.min_element() < -reach || to_node.max_element() > node.size_m() + reach {
        return;
    }
    let here = |k: SettlementKind| k == SettlementKind::Urithiru;
    if !world.settlements.iter().any(|s| here(s.kind)) {
        return;
    }
    let state = world.era_shown().tower;
    for s in details() {
        let p = to_node + s.pos.truncate().as_dvec2();
        let inside = p.min_element() >= 0.0 && p.max_element() < node.size_m();
        if !inside || s.min_lod > node.lod {
            continue;
        }
        out.extend(dressed(s, state).map(|s| Solid {
            pos: p.as_vec2().extend(s.pos.z + PLAZA_M),
            ..s
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_of_a_tier_run_from_the_hall_to_the_flat_east() {
        for (k, &(r, c)) in TIERS.iter().enumerate() {
            let side = Side::new(k, 1.0);
            let (a, b) = (side.at(0.0), side.at(side.length()));
            let gap = if k < HALL_TIERS { HALL_HALF_M } else { 0.0 };
            assert!(a.p.distance(Vec2::new(-r - c, gap)) < 0.1);
            assert!(b.p.distance(Vec2::new(0.0, r)) < 0.1);
            assert!(a.out.distance(Vec2::NEG_X) < 0.01 && b.out.distance(Vec2::Y) < 0.01);
        }
    }

    #[test]
    fn the_hall_and_the_atrium_are_open() {
        let free = |p: Vec3| {
            (masses().iter().chain(details())).all(|s| {
                let q = s.rot.inverse() * (p - s.pos);
                s.shape == Shape::Arch || (q.abs() - s.half).max_element() > 0.0
            })
        };
        for i in 0..40 {
            let x = -480.0 + i as f32 * 11.0;
            assert!(x < -415.0 || free(Vec3::new(x, 3.0, 112.0)), "above at {i}");
            assert!(
                free(Vec3::new(-480.0 + i as f32 * 11.0, 3.0, 2.0)),
                "hall at {i}"
            );
        }
        for i in 0..50 {
            assert!(
                free(Vec3::new(-28.0, 9.0, 12.0 + i as f32 * 11.0)),
                "atrium at {i}"
            );
        }
    }

    #[test]
    fn the_areas_of_the_eras_cover_what_changes() {
        assert_eq!(roshar_pack::TOWER_AREA.center, CENTER);
        assert_eq!(roshar_pack::RIFT_AREA.center, crate::rift::CENTER);
        for s in details() {
            let far = s.pos.truncate().length() + s.half.length();
            assert!((far as f64) < roshar_pack::TOWER_AREA.radius_m);
            let asleep = dressed(s, Tower::Dormant);
            assert!(asleep.is_none_or(|s| s.material != Material::StormlightGlass));
        }
    }

    #[test]
    fn ten_platforms_stand_apart_on_the_plaza() {
        let works = Works::default();
        for i in 0..10 {
            let p = works.platform(i);
            assert!(shelf(p) < -PLATFORM_M, "platform {i} at {p}");
            for j in 0..i {
                assert!(p.distance(works.platform(j)) > PLATFORM_M * 2.0 + 10.0);
            }
        }
    }
}
