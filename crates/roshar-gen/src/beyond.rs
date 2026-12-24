//! What stands in Shadesmar only: the far side of the Oathgates, Celebrant, Lasting Integrity, a lighthouse, and
//! the glass plants along the shores of the obsidian. Where each place is comes from the places in `world/lore`.
//!
//! The books give the outlines: white platforms on pillars with ramps around them, a harbour town, a huge open
//! box of stone with houses on the inside of its walls. Sizes, plans and all details are invented.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{DVec2, Quat, Vec2, Vec3};
use roshar_pack::{Material, Shape, Ship, Solid, WorldPack};

use crate::geology::{self, WarpAnchor};
use crate::noise::{grad_noise2, hash2, smoothstep, splitmix64, u64_to_f32};
use crate::{ships, tower};

type Tint = [f32; 3];
const WHITE: Tint = [0.86, 0.86, 0.90];
const STONE: Tint = [0.66, 0.66, 0.72];
const DARK: Tint = [0.42, 0.42, 0.52];
const WOOD: Tint = [0.62, 0.52, 0.46];
const OBSIDIAN: Tint = [0.030, 0.029, 0.038];
/// Lamps burn cold in the harbour and warm in the lighthouse.
const COLD: Tint = [0.80, 0.92, 1.0];
const WARM: Tint = [1.0, 0.80, 0.50];

const LIME: Material = Material::PaleLimestone;
const PRISM: Material = Material::Prism;

/// One of the places, with its parts relative to `center` and heights over the beads.
pub(crate) struct Site {
    pub center: DVec2,
    /// Nothing of it lies farther out.
    pub reach_m: f64,
    /// No plants grow within this distance.
    clear_m: f64,
    pub solids: Vec<Solid>,
}

struct Builder<'a> {
    world: &'a WorldPack,
    center: DVec2,
    anchors: Vec<WarpAnchor>,
    /// Where the parts are put: turned like this, then moved.
    frame: (Quat, Vec3),
    out: Vec<Solid>,
    roll: u64,
}

impl Builder<'_> {
    fn unit(&mut self) -> f32 {
        self.roll = splitmix64(self.roll);
        u64_to_f32(self.roll)
    }

    /// Below a point of the current frame, which has to be level.
    fn ground(&self, p: Vec2) -> f32 {
        let at = self.frame.1 + self.frame.0 * p.extend(0.0);
        let xy = self.center + at.truncate().as_dvec2();
        let geo = geology::geo_sample_fast(self.world, xy, &self.anchors);
        crate::shadesmar::ground_of(&geo, xy)
    }

    #[allow(clippy::too_many_arguments)]
    fn put(
        &mut self,
        at: Vec3,
        rot: Quat,
        half: Vec3,
        look: (Shape, Material),
        tint: Tint,
        lod: u8,
    ) {
        let (turn, base) = self.frame;
        self.out.push(Solid {
            pos: base + turn * at,
            rot: turn * rot,
            half,
            shape: look.0,
            material: look.1,
            tint,
            min_lod: lod,
        });
    }

    /// Upright box from `z.0` to `z.1`.
    #[allow(clippy::too_many_arguments)]
    fn block(
        &mut self,
        c: Vec2,
        half: Vec2,
        yaw: f32,
        z: (f32, f32),
        look: (Shape, Material),
        tint: Tint,
        lod: u8,
    ) {
        self.put(
            c.extend((z.0 + z.1) * 0.5),
            Quat::from_rotation_z(yaw),
            half.extend((z.1 - z.0) * 0.5),
            look,
            tint,
            lod,
        );
    }

    /// Round column with its radius below and above.
    fn column(&mut self, c: Vec2, r: (f32, f32), z: (f32, f32), m: Material, tint: Tint, lod: u8) {
        let half = Vec3::new(r.0, r.1, (z.1 - z.0) * 0.5);
        let at = c.extend((z.0 + z.1) * 0.5);
        self.put(at, Quat::IDENTITY, half, (Shape::Cylinder, m), tint, lod);
    }

    /// Wide round slab: four quarters, which are rounder than a column.
    fn disc(&mut self, c: Vec2, r: f32, z: (f32, f32), m: Material, tint: Tint, lod: u8) {
        for k in 0..4 {
            let yaw = k as f32 * FRAC_PI_2;
            // A quarter curves from its corner at (+x, -y) towards (-x, +y).
            let to = Vec2::from_angle(yaw).rotate(Vec2::new(-0.5, 0.5)) * r;
            self.block(
                c + to,
                Vec2::splat(r * 0.5),
                yaw,
                z,
                (Shape::Quarter, m),
                tint,
                lod,
            );
        }
    }

    fn beam(&mut self, a: Vec3, b: Vec3, half: Vec2, m: Material, tint: Tint, lod: u8) {
        let d = b - a;
        let flat = d.truncate();
        let rot = Quat::from_rotation_z(flat.y.atan2(flat.x))
            * Quat::from_rotation_y(-d.z.atan2(flat.length()));
        let half = Vec3::new(d.length() * 0.5, half.x, half.y);
        self.put((a + b) * 0.5, rot, half, (Shape::Box, m), tint, lod);
    }

    fn lamp(&mut self, p: Vec2, z: f32, high: f32, tint: Tint) {
        self.column(
            p,
            (0.16, 0.10),
            (z, z + high),
            Material::Bronze,
            [0.7, 0.66, 0.6],
            11,
        );
        let look = (Shape::Rock, Material::StormlightGlass);
        let at = p.extend(z + high + 0.35);
        self.put(
            at,
            Quat::IDENTITY,
            Vec3::new(0.34, 0.34, 0.5),
            look,
            tint,
            9,
        );
    }

    /// A glass plant with its foot at `at`.
    fn plant(&mut self, at: Vec3, shape: Shape, wide: f32, high: f32, tint: Tint, lod: u8) {
        let yaw = self.unit() * TAU;
        let half = Vec3::new(wide, wide, high * 0.5);
        let at = at + Vec3::Z * high * 0.5;
        self.put(
            at,
            Quat::from_rotation_z(yaw),
            half,
            (shape, PRISM),
            tint,
            lod,
        );
    }

    /// An Oathgate as it is here: a white pillar that stands in the beads, `high` metres tall, and a ramp that
    /// winds around it `turns` times from its top down to them.
    fn gate(&mut self, c: Vec2, start: f32, high: f32, turns: f32) {
        const R: f32 = 30.0;
        const WAY: f32 = 8.0;
        self.disc(c, R, (-12.0, high), LIME, WHITE, 4);
        self.disc(c, R + 0.7, (high - 5.0, high - 3.6), LIME, STONE, 8);
        self.disc(
            c,
            R - 1.5,
            (high, high + 0.12),
            Material::DarkAshlar,
            [0.8, 0.8, 0.95],
            7,
        );
        self.disc(c, R - 3.4, (high, high + 0.22), LIME, WHITE, 7);
        self.disc(
            c,
            11.0,
            (high, high + 0.34),
            Material::DarkAshlar,
            [0.8, 0.8, 0.95],
            8,
        );
        self.disc(c, 9.6, (high, high + 0.46), LIME, WHITE, 8);
        for i in 0..10 {
            let out = Vec2::from_angle((i as f32 + 0.5) / 10.0 * TAU);
            let yaw = out.y.atan2(out.x);
            let z = (high, high + 0.32);
            let look = (Shape::Box, Material::DarkAshlar);
            let half = Vec2::new(7.6, 0.55);
            self.block(c + out * 18.6, half, yaw, z, look, [0.8, 0.8, 0.95], 9);
            self.lamp(c + out * (R - 2.4), high, 2.6, COLD);
        }
        let steps = (turns * 30.0).round() as usize;
        let drop = high + 0.6;
        let at = |i: f32| {
            let a = start + i / steps as f32 * turns * TAU;
            (c + Vec2::from_angle(a) * (R + WAY * 0.5)).extend(high - 0.7 - drop * i / steps as f32)
        };
        for i in 0..steps {
            let (a, b) = (at(i as f32), at(i as f32 + 1.0));
            let over = (b - a) * 0.09;
            self.beam(
                a - over,
                b + over,
                Vec2::new(WAY * 0.5, 0.7),
                LIME,
                STONE,
                6,
            );
            let mid = (a + b) * 0.5;
            let out = (mid.truncate() - c).normalize();
            let edge = (out * (WAY * 0.5 - 0.25)).extend(1.0);
            self.beam(
                a + edge - over,
                b + edge + over,
                Vec2::new(0.25, 0.45),
                LIME,
                WHITE,
                9,
            );
            // Brackets carry the way.
            if i % 3 == 1 && mid.z > 5.0 {
                let foot = (c + out * (R - 0.4)).extend(mid.z - 5.4);
                let tip = mid + (out * WAY * 0.38).extend(-0.6);
                self.beam(foot, tip, Vec2::new(0.8, 0.6), LIME, STONE, 9);
            }
        }
        // It ends on a landing among the beads.
        let end = at(steps as f32);
        self.disc(end.truncate(), 7.5, (-6.0, 0.55), LIME, STONE, 8);
    }

    /// The lighthouse stands on a narrow arm of obsidian, with beads on both sides.
    fn lighthouse(&mut self) {
        let z = self.ground(Vec2::ZERO);
        self.rocks(Vec2::new(44.0, 0.0), 46.0, 34);
        self.column(Vec2::ZERO, (9.5, 8.8), (z - 6.0, z + 2.2), LIME, STONE, 7);
        let rings = [(6.4, 5.7), (5.7, 5.1), (5.1, 4.6), (4.6, 4.2)];
        for (k, r) in rings.into_iter().enumerate() {
            let (low, tint) = (z + 2.2 + k as f32 * 8.5, [WHITE, STONE][k % 2]);
            self.column(Vec2::ZERO, r, (low, low + 8.5), LIME, tint, 5);
            let out = Vec2::from_angle(0.6 + k as f32 * 1.9);
            let yaw = out.y.atan2(out.x);
            let look = (Shape::Box, Material::StormlightGlass);
            let half = Vec2::new(0.12, 0.5);
            self.block(
                out * r.0 * 0.95,
                half,
                yaw,
                (low + 3.0, low + 5.0),
                look,
                WARM,
                9,
            );
        }
        let top = z + 36.2;
        self.column(Vec2::ZERO, (4.2, 6.4), (top, top + 1.4), LIME, STONE, 7);
        for i in 0..12 {
            let a = i as f32 / 12.0 * TAU;
            let b = a + TAU / 12.0;
            let on = |a: f32, up: f32| (Vec2::from_angle(a) * 6.1).extend(top + 1.4 + up);
            let iron = Material::Bronze;
            self.beam(
                on(a, 0.0),
                on(a, 1.1) + Vec3::X * 0.01,
                Vec2::splat(0.06),
                iron,
                DARK,
                11,
            );
            self.beam(on(a, 1.1), on(b, 1.1), Vec2::splat(0.06), iron, DARK, 10);
            let post = Vec2::from_angle(a) * 3.3;
            if i % 2 == 0 {
                self.column(post, (0.16, 0.16), (top + 1.4, top + 6.4), iron, DARK, 9);
            }
        }
        self.column(
            Vec2::ZERO,
            (2.2, 2.2),
            (top + 2.0, top + 5.8),
            Material::StormlightGlass,
            WARM,
            4,
        );
        let roof = Vec3::new(4.4, 4.4, 1.7);
        self.put(
            Vec3::Z * (top + 8.1),
            Quat::IDENTITY,
            roof,
            (Shape::Bulb, Material::Bronze),
            [0.5, 0.62, 0.66],
            6,
        );

        // The keeper's house with its shop, and a landing for ships.
        let house = Vec2::new(-15.0, -14.0);
        let g = self.ground(house);
        let half = Vec2::new(8.0, 5.0);
        self.block(
            house,
            half + 0.4,
            0.3,
            (g - 5.0, g + 0.5),
            (Shape::Box, LIME),
            STONE,
            9,
        );
        self.block(
            house,
            half,
            0.3,
            (g + 0.5, g + 7.1),
            (Shape::Box, Material::Facade),
            WHITE,
            7,
        );
        self.block(
            house,
            half + 0.7,
            0.3,
            (g + 7.1, g + 10.6),
            (Shape::GableRoof, Material::StormRoof),
            [0.5, 0.56, 0.72],
            7,
        );
        self.lamp(house + Vec2::new(9.0, 8.0), g, 3.2, WARM);
        let from = self.shore(Vec2::new(0.0, 26.0), Vec2::X);
        self.pier(from, Vec2::X, 46.0, 2.6);
        let ship = from + Vec2::new(28.0, 9.0);
        self.ship(ship, 0.08, 27.0);
    }

    /// Obsidian boulders, larger in the middle.
    fn rocks(&mut self, c: Vec2, r: f32, count: usize) {
        for _ in 0..count {
            let (a, far) = (self.unit() * TAU, self.unit().sqrt());
            let p = c + Vec2::from_angle(a) * r * far;
            let size = (2.0 + 5.5 * self.unit()) * (1.15 - 0.7 * far);
            let half = Vec3::new(size, size * (0.7 + 0.5 * self.unit()), size * 0.75);
            let yaw = Quat::from_rotation_z(self.unit() * TAU);
            let lean = Quat::from_rotation_x(self.unit() - 0.5);
            let at = p.extend(size * 0.15);
            self.put(at, yaw * lean, half, (Shape::Rock, PRISM), OBSIDIAN, 7);
        }
    }

    /// Where the beads begin, going from `p` along `out`.
    fn shore(&self, p: Vec2, out: Vec2) -> Vec2 {
        let mut at = 0.0;
        while at < 900.0 && self.ground(p + out * at) > 0.4 {
            at += 4.0;
        }
        p + out * at
    }

    /// Planks on posts from the shore over the beads.
    fn pier(&mut self, from: Vec2, out: Vec2, long: f32, wide: f32) {
        const TOP: f32 = 4.2;
        let yaw = out.y.atan2(out.x);
        let look = (Shape::Box, Material::Timber);
        let mid = from + out * (long * 0.5 - 3.0);
        self.block(
            mid,
            Vec2::new(long * 0.5 + 3.0, wide),
            yaw,
            (TOP - 0.5, TOP),
            look,
            WOOD,
            7,
        );
        // Down from the bank to the planks.
        let bank = from - out * 17.0;
        let a = bank.extend(self.ground(bank) + 0.1);
        let b = (from - out * 4.0).extend(TOP - 0.25);
        self.beam(a, b, Vec2::new(wide, 0.25), Material::Timber, WOOD, 8);
        let posts = (long / 12.0) as usize;
        for i in 0..=posts {
            for side in [-1.0, 1.0] {
                let p = from + out * (i as f32 * 12.0 + 1.0) + out.perp() * side * wide;
                self.column(
                    p,
                    (0.42, 0.36),
                    (-5.0, TOP + 1.1),
                    Material::Timber,
                    WOOD,
                    9,
                );
                if i % 3 == 1 && side > 0.0 {
                    self.lamp(p + out * 1.2, TOP, 3.0, COLD);
                }
            }
        }
    }

    fn ship(&mut self, at: Vec2, yaw: f32, length_m: f32) {
        let tint = [[0.62, 0.30, 0.34], [0.30, 0.42, 0.62], [0.72, 0.70, 0.62]];
        let tint = tint[(self.unit() * 3.0) as usize % 3];
        let ship = Ship {
            pos: at,
            yaw,
            length_m,
            sails: false,
            tint,
        };
        ships::emit(&ship, |s| {
            self.put(
                s.pos,
                s.rot,
                s.half,
                (s.shape, s.material),
                s.tint,
                s.min_lod,
            );
        });
    }

    /// Celebrant: streets of houses in the styles of many worlds behind a quay with long piers.
    fn harbour_town(&mut self) {
        const HALF: f32 = 330.0;
        // From the beads, so that no headland is left outside.
        let front = |b: &Self, y: f32| {
            let far = (0..200).map(|i| 500.0 - i as f32 * 4.0);
            let mut land = far.skip_while(|&x| b.ground(Vec2::new(x, y)) <= 0.4);
            land.next().unwrap_or(0.0) + 4.0
        };
        // The quay follows the bank in stretches.
        const STEP: f32 = 24.0;
        let count = (2.0 * HALF / STEP) as usize;
        let edge: Vec<f32> = (0..=count)
            .map(|i| front(self, i as f32 * STEP - HALF))
            .collect();
        let line = |y: f32| {
            let at = ((y + HALF) / STEP).clamp(0.0, count as f32 - 0.001);
            let i = at as usize;
            edge[i] + (edge[i + 1] - edge[i]) * at.fract()
        };
        const QUAY: f32 = 9.6;
        for i in 0..count {
            let y = i as f32 * STEP - HALF;
            let (a, b) = (Vec2::new(edge[i], y), Vec2::new(edge[i + 1], y + STEP));
            let along = (b - a).normalize();
            let back = along.perp() * 11.0;
            let mid = (a + b) * 0.5 + back;
            let half = Vec2::new((b - a).length() * 0.5 + 1.0, 13.0);
            let yaw = along.y.atan2(along.x);
            self.block(mid, half, yaw, (-5.0, QUAY), (Shape::Box, LIME), STONE, 6);
            let kerb = (a + b) * 0.5 - along.perp() * 1.6;
            self.block(
                kerb,
                Vec2::new(half.x, 0.4),
                yaw,
                (QUAY, QUAY + 0.5),
                (Shape::Box, LIME),
                WHITE,
                9,
            );
            self.lamp(a + back * 0.35, QUAY, 4.0, COLD);
        }
        for i in 0..7 {
            let y = (i as f32 - 3.0) * 92.0 + 10.0 * (self.unit() - 0.5);
            let from = Vec2::new(line(y) + 2.0, y);
            let long = 130.0 + 70.0 * self.unit();
            self.pier(from, Vec2::X, long, 4.0);
            for side in [-1.0f32, 1.0] {
                let mut x = 26.0;
                loop {
                    let size = 24.0 + 22.0 * self.unit();
                    if x + size > long + 8.0 {
                        break;
                    }
                    if self.unit() < 0.72 {
                        let turned = if self.unit() < 0.5 { PI } else { 0.0 };
                        let off = side * (5.2 + size * 0.15);
                        let at = from + Vec2::new(x + size * 0.5, off);
                        let yaw = turned + 0.05 * (self.unit() - 0.5);
                        self.ship(at, yaw, size);
                    }
                    x += size * 1.25;
                }
            }
        }
        // Storehouses along the quay, streets behind them, and a market in the middle.
        for row in 0..22 {
            for col in 0..34 {
                // Every third gap is a street.
                let y = (col as f32 - 16.5) * 17.2 + (col / 3) as f32 * 5.0 - 27.5;
                let store = row == 0;
                let x = line(y) - 34.0 - row as f32 * 17.0 - (row / 2) as f32 * 8.0;
                let p = Vec2::new(x, y);
                let far = Vec2::new((line(y) - x) / 480.0, y / 330.0).length();
                let market = Vec2::new(x - line(0.0) + 210.0, y).length();
                if far > 1.0 || market < 40.0 {
                    continue;
                }
                let z = self.ground(p);
                let paving = (Shape::Box, Material::FieldStone);
                let (c, half) = (p + Vec2::new(-2.0, 2.0), Vec2::new(12.8, 11.3));
                self.block(c, half, 0.0, (z - 5.0, z + 0.12), paving, STONE, 8);
                if market < 52.0 || self.unit() < 0.04 + 0.45 * smoothstep(0.6, 1.0, far) {
                    continue;
                }
                if !store && self.unit() < 0.035 {
                    self.tower(p);
                } else {
                    self.town_house(p, store, far);
                }
            }
        }
        self.market(Vec2::new(line(0.0) - 210.0, 0.0));
        for i in 0..60 {
            let y = (i as f32 / 60.0 - 0.5) * 600.0;
            let p = Vec2::new(line(y) - 8.0 - 8.0 * self.unit(), y + 6.0 * self.unit());
            let size = 0.6 + 0.9 * self.unit();
            let yaw = self.unit() * 3.0;
            self.block(
                p,
                Vec2::splat(size),
                yaw,
                (QUAY, QUAY + size * 1.7),
                (Shape::Box, Material::Timber),
                WOOD,
                11,
            );
        }
    }

    /// A slender tower that rises over the roofs.
    fn tower(&mut self, p: Vec2) {
        let z = self.ground(p);
        let high = 22.0 + 16.0 * self.unit();
        let tone = 0.75 + 0.3 * self.unit();
        let walls = [WHITE, [0.62, 0.74, 0.90], [0.86, 0.72, 0.60]];
        let wall = walls[(self.unit() * 3.0) as usize % 3].map(|c| c * tone);
        let (top, still) = (z + high, Quat::IDENTITY);
        self.column(p, (4.6, 4.0), (z - 4.0, top), LIME, wall, 6);
        self.column(p, (4.0, 5.2), (top, top + 1.6), LIME, STONE, 7);
        for i in 0..6 {
            let post = p + Vec2::from_angle(i as f32 / 6.0 * TAU) * 4.2;
            self.column(post, (0.35, 0.35), (top + 1.6, top + 6.2), LIME, WHITE, 8);
        }
        let look = (Shape::Rock, Material::StormlightGlass);
        self.put(p.extend(top + 3.6), still, Vec3::splat(1.0), look, COLD, 7);
        let (look, half) = ((Shape::Bulb, Material::Bronze), Vec3::new(5.0, 5.0, 3.6));
        self.put(
            p.extend(top + 9.4),
            still,
            half,
            look,
            [0.36, 0.56, 0.66],
            6,
        );
    }

    fn town_house(&mut self, p: Vec2, store: bool, far: f32) {
        let z = self.ground(p);
        let yaw = 0.06 * (self.unit() - 0.5);
        let pick = self.unit();
        let shade = 0.72 + 0.4 * self.unit();
        let paint = [
            [0.98, 0.92, 0.84],
            [0.66, 0.78, 0.96],
            [0.92, 0.70, 0.62],
            [0.70, 0.90, 0.80],
            [0.86, 0.78, 0.98],
        ][(self.unit() * 5.0) as usize % 5]
            .map(|c| c * shade);
        let roof = [[0.40, 0.44, 0.60], [0.60, 0.34, 0.32], [0.34, 0.50, 0.50]]
            [(self.unit() * 3.0) as usize % 3];
        let storeys = if store {
            2.0
        } else {
            2.0 + (self.unit() * 3.2 * (1.2 - far)).floor()
        };
        let half = if store {
            Vec2::new(9.0, 9.6)
        } else {
            Vec2::new(6.4 + 1.4 * self.unit(), 7.0 + 2.6 * self.unit())
        };
        let (low, top) = (z + 0.4, z + 0.4 + storeys * 3.3);
        self.block(
            p,
            half + 0.35,
            yaw,
            (z - 4.0, low),
            (Shape::Box, LIME),
            STONE,
            10,
        );
        let wall = match pick {
            _ if store => Material::OchrePlaster,
            v if v < 0.62 => Material::Facade,
            _ => Material::Lattice,
        };
        self.block(p, half, yaw, (low, top), (Shape::Box, wall), paint, 7);
        match self.unit() {
            v if store || v < 0.42 => {
                let look = (Shape::GableRoof, Material::StormRoof);
                self.block(p, half + 0.6, yaw, (top, top + 3.6), look, roof, 7);
            }
            v if v < 0.70 => {
                let look = (Shape::HipRoof, Material::StormRoof);
                self.block(p, half + 0.6, yaw, (top, top + 3.2), look, roof, 7);
            }
            v => {
                self.block(
                    p,
                    half + 0.3,
                    yaw,
                    (top, top + 0.7),
                    (Shape::Box, LIME),
                    WHITE,
                    8,
                );
                if v > 0.86 {
                    let r = half.min_element() * 0.72;
                    let at = p.extend(top + 0.7 + r * 0.7);
                    let look = (Shape::Bulb, Material::Bronze);
                    self.put(at, Quat::IDENTITY, Vec3::new(r, r, r * 0.75), look, roof, 7);
                }
            }
        }
        if store {
            let look = (Shape::Box, Material::Timber);
            let door = p + Vec2::new(half.x + 0.05, 0.0);
            self.block(
                door,
                Vec2::new(0.12, 2.2),
                0.0,
                (low, low + 4.2),
                look,
                WOOD,
                9,
            );
        } else if self.unit() < 0.5 {
            self.lamp(p + Vec2::new(half.x + 2.6, half.y - 1.0), z, 3.4, WARM);
        }
    }

    /// An open hall under a dome, and stalls around it.
    fn market(&mut self, c: Vec2) {
        let z = self.ground(c);
        self.disc(c, 46.0, (z - 5.0, z + 0.3), LIME, STONE, 7);
        self.disc(c, 19.0, (z, z + 1.2), LIME, WHITE, 7);
        for i in 0..14 {
            let p = c + Vec2::from_angle(i as f32 / 14.0 * TAU) * 16.5;
            self.column(p, (0.95, 0.8), (z + 1.2, z + 11.0), LIME, WHITE, 7);
        }
        self.disc(c, 18.2, (z + 11.0, z + 13.2), LIME, WHITE, 6);
        let half = Vec3::new(16.0, 16.0, 6.5);
        let look = (Shape::Cupola, Material::Bronze);
        self.put(
            c.extend(z + 13.2 + 6.5),
            Quat::IDENTITY,
            half,
            look,
            [0.42, 0.62, 0.72],
            5,
        );
        for i in 0..22 {
            let a = i as f32 / 22.0 * TAU;
            let (p, yaw) = (c + Vec2::from_angle(a) * 33.0, a + FRAC_PI_2);
            let cloth = [
                [0.72, 0.26, 0.30],
                [0.26, 0.46, 0.70],
                [0.86, 0.72, 0.38],
                [0.36, 0.60, 0.46],
            ][i % 4];
            self.block(
                p,
                Vec2::new(2.4, 1.2),
                yaw,
                (z, z + 1.3),
                (Shape::Box, Material::Timber),
                WOOD,
                10,
            );
            self.block(
                p,
                Vec2::new(3.0, 2.2),
                yaw,
                (z + 3.0, z + 4.0),
                (Shape::GableRoof, Material::Canvas),
                cloth,
                9,
            );
            for (x, y) in [(-2.8, -2.0), (2.8, -2.0), (-2.8, 2.0), (2.8, 2.0)] {
                let post = p + Vec2::from_angle(yaw).rotate(Vec2::new(x, y));
                self.column(post, (0.09, 0.09), (z, z + 3.1), Material::Timber, WOOD, 11);
            }
        }
        for i in 0..8 {
            self.lamp(
                c + Vec2::from_angle(i as f32 / 8.0 * TAU + 0.2) * 42.0,
                z + 0.3,
                4.0,
                WARM,
            );
        }
    }

    /// Lasting Integrity: four walls without a roof. Inside, down is towards whichever wall one stands on, so
    /// each of them is a street of its own.
    fn fortress(&mut self) {
        const HALF: Vec2 = Vec2::new(130.0, 100.0);
        const HIGH: f32 = 150.0;
        const THICK: f32 = 14.0;
        const FLOOR: f32 = 12.8;
        let wall = Material::PaleLimestone;
        self.block(
            Vec2::ZERO,
            HALF,
            0.0,
            (-8.0, FLOOR),
            (Shape::Box, wall),
            STONE,
            4,
        );
        for (axis, side) in [(0, -1.0f32), (0, 1.0), (1, -1.0), (1, 1.0)] {
            let out = if axis == 0 { Vec2::X } else { Vec2::Y } * side;
            let (deep, long) = if axis == 0 {
                (HALF.x, HALF.y)
            } else {
                (HALF.y, HALF.x)
            };
            let yaw = out.y.atan2(out.x);
            let turned = |x: f32, y: f32| Vec2::from_angle(yaw).rotate(Vec2::new(x, y));
            // The way in is through the wall to the north.
            let gated = axis == 1 && side > 0.0;
            let c = turned(deep - THICK * 0.5, 0.0);
            let z = (FLOOR - 1.0, HIGH);
            if gated {
                const GATE: f32 = 9.0;
                let w = (long - GATE) * 0.5;
                for s in [-1.0, 1.0] {
                    let c = turned(deep - THICK * 0.5, s * (GATE + w));
                    self.block(
                        c,
                        Vec2::new(THICK * 0.5, w),
                        yaw,
                        z,
                        (Shape::Box, wall),
                        STONE,
                        4,
                    );
                }
                self.block(
                    c,
                    Vec2::new(THICK * 0.5, GATE + 0.2),
                    yaw,
                    (FLOOR + 27.0, HIGH),
                    (Shape::Box, wall),
                    STONE,
                    4,
                );
                let arch = Vec2::new(GATE, THICK * 0.5);
                self.block(
                    c,
                    arch,
                    yaw + FRAC_PI_2,
                    (FLOOR + 18.0, FLOOR + 27.0),
                    (Shape::Arch, wall),
                    WHITE,
                    5,
                );
                // A ramp up to it.
                let foot = turned(deep + 70.0, 0.0);
                let a = foot.extend(self.ground(foot));
                self.beam(
                    a,
                    turned(deep - 1.0, 0.0).extend(FLOOR - 1.0),
                    Vec2::new(GATE + 3.0, 1.0),
                    wall,
                    WHITE,
                    7,
                );
            } else {
                self.block(
                    c,
                    Vec2::new(THICK * 0.5, long),
                    yaw,
                    z,
                    (Shape::Box, wall),
                    STONE,
                    4,
                );
            }
            // Outside only pilasters and ledges break the smooth walls.
            let bays = (long / 13.0) as i32;
            for k in -bays..=bays {
                let y = k as f32 * long / (bays as f32 + 0.35);
                if gated && y.abs() < 12.0 {
                    continue;
                }
                let p = turned(deep + 0.6, y);
                self.block(
                    p,
                    Vec2::new(1.4, 2.1),
                    yaw,
                    (4.0, HIGH - 8.0),
                    (Shape::Box, wall),
                    WHITE,
                    6,
                );
            }
            for (up, wide, thick) in [
                (HIGH - 5.0, 2.6, 5.0),
                (HIGH * 0.62, 1.5, 1.6),
                (FLOOR + 30.0, 1.5, 1.6),
            ] {
                let c = turned(deep + wide * 0.5, 0.0);
                self.block(
                    c,
                    Vec2::new(wide * 0.5 + 0.4, long + wide),
                    yaw,
                    (up - thick * 0.5, up + thick * 0.5),
                    (Shape::Box, wall),
                    WHITE,
                    6,
                );
            }

            // On its inside, up is towards the middle of the fortress.
            let up = (-out).extend(0.0);
            let along = Vec3::Z;
            let turn = Quat::from_mat3(&glam::Mat3::from_cols(along.cross(up), along, up));
            let base = turned(deep - THICK, 0.0).extend((FLOOR + HIGH) * 0.5);
            self.frame = (turn, base);
            self.quarter_of_town(Vec2::new(long - THICK, (HIGH - FLOOR) * 0.5), gated);
            self.frame = (Quat::IDENTITY, Vec3::ZERO);
        }
        self.frame = (Quat::IDENTITY, Vec3::Z * FLOOR);
        self.garden(HALF - THICK - 6.0);
        self.frame = (Quat::IDENTITY, Vec3::ZERO);
    }

    /// Streets, houses and trees on level ground of the given size, in the current frame.
    fn quarter_of_town(&mut self, half: Vec2, gated: bool) {
        let path = [0.60, 0.60, 0.70];
        for x in [-0.5f32, 0.0, 0.5] {
            if x == 0.0 && gated {
                continue;
            }
            let c = Vec2::new(x * half.x * 1.1, 0.0);
            self.block(
                c,
                Vec2::new(2.0, half.y - 4.0),
                0.0,
                (-0.2, 0.18),
                (Shape::Box, LIME),
                path,
                8,
            );
        }
        for y in [-0.45f32, 0.35] {
            let c = Vec2::new(0.0, y * half.y);
            if !(gated && y < 0.0) {
                self.block(
                    c,
                    Vec2::new(half.x - 4.0, 2.0),
                    0.0,
                    (-0.2, 0.22),
                    (Shape::Box, LIME),
                    path,
                    8,
                );
            }
        }
        let (nx, ny) = ((half.x / 11.0) as i32, (half.y / 11.0) as i32);
        for i in -nx..=nx {
            for j in -ny..=ny {
                let p = Vec2::new(i as f32, j as f32) * 10.4
                    + Vec2::new(self.unit(), self.unit()) * 1.6;
                // Off the paths, the corners and the gate.
                let near = |v: f32, line: f32, wide: f32| (v - line).abs() < wide;
                let street = [-0.55, 0.0, 0.55]
                    .iter()
                    .any(|&x| near(p.x, x * half.x, 6.8))
                    || [-0.45, 0.35].iter().any(|&y| near(p.y, y * half.y, 6.8));
                let edge = p.x.abs() > half.x - 14.0 || p.y.abs() > half.y - 9.0;
                if street || edge || (gated && p.x.abs() < 22.0 && p.y < -half.y + 44.0) {
                    continue;
                }
                let roll = self.unit();
                if roll < 0.52 {
                    let size = Vec2::new(3.4 + 1.2 * self.unit(), 3.2 + 1.2 * self.unit());
                    let high = 3.3 * (1.0 + (self.unit() * 2.4).floor());
                    let tone = 0.80 + 0.24 * self.unit();
                    let look = (Shape::Box, Material::Facade);
                    self.block(p, size, 0.0, (-0.5, high), look, WHITE.map(|c| c * tone), 8);
                    let roof = if self.unit() < 0.5 {
                        Shape::HipRoof
                    } else {
                        Shape::GableRoof
                    };
                    let slate = [0.44, 0.50, 0.64];
                    self.block(
                        p,
                        size + 0.4,
                        0.0,
                        (high, high + 2.1),
                        (roof, Material::StormRoof),
                        slate,
                        8,
                    );
                } else if roll < 0.86 {
                    let high = 3.5 + 4.0 * self.unit();
                    let tint = colour(self.unit(), 1.0);
                    self.plant(p.extend(0.0), Shape::Coral, high * 0.42, high, tint, 9);
                } else {
                    let tint = colour(self.unit(), 0.9);
                    self.plant(p.extend(0.0), Shape::Fronds, 1.4, 1.6, tint, 10);
                }
            }
        }
    }

    /// The floor: paths around a still pool, and beds of glass plants.
    fn garden(&mut self, half: Vec2) {
        let path = [0.86, 0.86, 0.94];
        self.disc(Vec2::ZERO, 21.0, (-0.2, 0.7), LIME, WHITE, 7);
        self.disc(Vec2::ZERO, 19.4, (-0.2, 0.74), PRISM, [0.05, 0.10, 0.16], 7);
        for i in 0..4 {
            let out = Vec2::from_angle(i as f32 * FRAC_PI_2);
            let far = (out.abs() * half).max_element();
            let c = out * (21.0 + far) * 0.5;
            let half = Vec2::new((far - 21.0) * 0.5, 3.2);
            self.block(
                c,
                half,
                i as f32 * FRAC_PI_2,
                (-0.2, 0.16),
                (Shape::Box, LIME),
                path,
                7,
            );
        }
        for _ in 0..210 {
            let p = Vec2::new(self.unit() * 2.0 - 1.0, self.unit() * 2.0 - 1.0) * half;
            if p.length() < 26.0 || p.x.abs().min(p.y.abs()) < 7.0 {
                continue;
            }
            let bed = grad_noise2(0x6A2D, p.as_dvec2() / 30.0) * 0.5 + 0.5;
            let tint = colour(bed + 0.2 * self.unit(), 1.0);
            if self.unit() < 0.3 {
                let high = 5.0 + 7.0 * self.unit();
                self.plant(p.extend(0.0), Shape::Coral, high * 0.42, high, tint, 8);
            } else {
                let high = 1.0 + 1.4 * self.unit();
                self.plant(p.extend(0.0), Shape::Fronds, high * 0.9, high, tint, 10);
            }
        }
        for i in 0..12 {
            self.lamp(
                Vec2::from_angle(i as f32 / 12.0 * TAU) * 23.5,
                0.1,
                3.2,
                COLD,
            );
        }
    }
}

/// A colour of glass, going round from sea green over blue and violet to rose and amber.
fn colour(turn: f32, light: f32) -> Tint {
    const GLASS: [Tint; 5] = [
        [0.10, 0.56, 0.50],
        [0.12, 0.30, 0.74],
        [0.40, 0.18, 0.72],
        [0.76, 0.18, 0.40],
        [0.86, 0.46, 0.12],
    ];
    let at = turn.rem_euclid(1.0) * GLASS.len() as f32;
    let (i, t) = (at as usize % GLASS.len(), at.fract());
    let (a, b) = (GLASS[i], GLASS[(i + 1) % GLASS.len()]);
    std::array::from_fn(|k| (a[k] + (b[k] - a[k]) * t) * light)
}

/// Everything that stands in Shadesmar, from the places of the lore.
pub(crate) fn sites(world: &WorldPack) -> Vec<Site> {
    let mut out = Vec::new();
    for entry in &world.lore.entries {
        let Some(place) = entry.place().filter(|p| p.shadesmar) else {
            continue;
        };
        let pad = DVec2::splat(4_000.0);
        let mut b = Builder {
            world,
            center: place.pos,
            anchors: geology::filter_warp_anchors(world, place.pos - pad, place.pos + pad),
            frame: (Quat::IDENTITY, Vec3::ZERO),
            out: Vec::new(),
            roll: hash2(0xB3A2, place.pos.x as i64, place.pos.y as i64),
        };
        let clear_m = match entry.id.as_str() {
            "places/nohadons-stairways" => {
                for i in 0..10 {
                    let off = (roshar_pack::TOWER_AREA.center - place.pos).as_vec2();
                    let c = off + tower::oathgate(i);
                    b.gate(c, i as f32 * 2.4, 140.0, 4.0);
                }
                0.0
            }
            "places/celebrant" => {
                // Its shore looks north-east.
                b.frame.0 = Quat::from_rotation_z(0.68);
                b.harbour_town();
                620.0
            }
            "places/lasting-integrity" => {
                b.fortress();
                185.0
            }
            "places/riinos-lighthouse" => {
                b.lighthouse();
                30.0
            }
            id if id.ends_with("-oathgate") => {
                let start = b.unit() * TAU;
                b.gate(Vec2::ZERO, start, 30.0, 1.25);
                50.0
            }
            _ => continue,
        };
        let reach = |s: &Solid| (s.pos.truncate().length() + s.half.length()) as f64;
        out.push(Site {
            center: place.pos,
            reach_m: b.out.iter().map(reach).fold(0.0, f64::max),
            clear_m,
            solids: b.out,
        });
    }
    out
}

/// Glass plants of an area `size` metres wide, relative to its corner. They crowd along the shores and grow
/// rare on the open obsidian. `trees` are the tall ones.
pub(crate) fn plants(
    world: &WorldPack,
    sites: &[Site],
    origin: DVec2,
    size: f64,
    trees: bool,
) -> Vec<Solid> {
    let step = if trees { 25.6 } else { 6.4 };
    let n = (size / step).round() as i64;
    let pad = DVec2::splat(4_000.0);
    let anchors = geology::filter_warp_anchors(world, origin - pad, origin + size + pad);
    let sites: Vec<&Site> = (sites.iter())
        .filter(|s| s.center.distance(s.center.clamp(origin, origin + size)) < s.clear_m)
        .collect();
    let mut out = Vec::new();
    for y in 0..n {
        for x in 0..n {
            let cell = (origin / step).round().as_i64vec2() + glam::I64Vec2::new(x, y);
            let mut roll = hash2(if trees { 0x7EE5 } else { 0xF207 }, cell.x, cell.y);
            let mut unit = || {
                roll = splitmix64(roll);
                u64_to_f32(roll)
            };
            let p =
                (DVec2::new(x as f64, y as f64) + DVec2::new(unit() as f64, unit() as f64)) * step;
            let xy = origin + p;
            let patch = grad_noise2(0x91A5, xy / if trees { 160.0 } else { 47.0 }) * 0.5 + 0.5;
            let chance = unit();
            // Cheap tests first: the ground is what takes time.
            if chance > patch * 1.3 || sites.iter().any(|s| s.center.distance(xy) < s.clear_m) {
                continue;
            }
            let geo = geology::geo_sample_fast(world, xy, &anchors);
            let bank = geo.shore_sdf_m;
            if bank < 6.0 {
                continue;
            }
            let near = (-(bank - 6.0) / if trees { 130.0 } else { 75.0 }).exp();
            let most = if trees {
                0.42 * near
            } else {
                1.1 * near + 0.05
            };
            if chance > most * smoothstep(0.24, 0.62, patch) {
                continue;
            }
            let z = crate::shadesmar::ground_of(&geo, xy);
            let bed = grad_noise2(0xC010, xy / 230.0) * 0.9 + 0.5;
            let mut grow = |at: Vec2, shape: Shape, wide: f32, high: f32| {
                let tint = colour(bed + 0.16 * unit(), 0.8 + 0.4 * unit());
                let ground = if at == Vec2::ZERO {
                    z
                } else {
                    let xy = xy + at.as_dvec2();
                    crate::shadesmar::ground_of(&geology::geo_sample_fast(world, xy, &anchors), xy)
                };
                out.push(Solid {
                    pos: (p.as_vec2() + at).extend(ground + high * 0.5 - 0.05),
                    rot: Quat::from_rotation_z(unit() * TAU),
                    half: Vec3::new(wide, wide, high * 0.5),
                    shape,
                    material: PRISM,
                    tint,
                    min_lod: 0,
                });
            };
            let kind = hash2(0x51ED, cell.x, cell.y);
            let size = u64_to_f32(splitmix64(kind));
            if trees {
                let high = 4.5 + 7.5 * size * size;
                grow(Vec2::ZERO, Shape::Coral, high * 0.44, high);
                continue;
            }
            match kind % 10 {
                0..=5 => grow(
                    Vec2::ZERO,
                    Shape::Fronds,
                    0.6 + 0.8 * size,
                    0.7 + 1.1 * size,
                ),
                6..=7 => grow(Vec2::ZERO, Shape::Coral, 0.5 + 0.6 * size, 1.1 + 1.4 * size),
                _ => {
                    for k in 0..3 {
                        let far = 0.35 + 0.3 * k as f32;
                        let at = Vec2::from_angle(k as f32 * 2.3 + size * 6.0) * far;
                        let r = 0.42 - 0.09 * k as f32;
                        grow(at, Shape::Bulb, r, r * (2.2 + size));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::{CellId, THERE, TIER_COUNT, generate_object_cell};
    use crate::tests::real_world;

    #[test]
    fn every_part_of_shadesmar_is_in_one_cell() {
        let Some(world) = real_world() else { return };
        let sites = sites(world);
        // Eight Oathgates, the stairways, two towns and a lighthouse.
        assert_eq!(sites.len(), 12);
        for site in &sites {
            let mut found = 0;
            for tier in THERE..TIER_COUNT {
                let (lo, hi) = (site.center - site.reach_m, site.center + site.reach_m);
                let (a, b) = (CellId::at(tier, lo), CellId::at(tier, hi));
                for y in a.y..=b.y {
                    for x in a.x..=b.x {
                        let cell = generate_object_cell(world, CellId { tier, x, y });
                        assert!(cell.plants.is_empty());
                        let own = cell.solids.iter().filter(|s| {
                            let p = cell.id.origin_m() + s.solid.pos.truncate().as_dvec2();
                            let plant = s.solid.material == PRISM && s.solid.min_lod == 0;
                            !plant && p.distance(site.center) <= site.reach_m
                        });
                        found += own.count();
                    }
                }
            }
            assert_eq!(found, site.solids.len(), "at {}", site.center);
        }
    }

    #[test]
    fn glass_plants_stand_on_the_obsidian_and_out_of_the_towns() {
        let Some(world) = real_world() else { return };
        let sites = sites(world);
        let town = &sites.iter().find(|s| s.clear_m > 600.0).unwrap();
        let mut count = 0;
        for (dx, dy) in [
            (0.0, 0.0),
            (-900.0, 0.0),
            (-600.0, 900.0),
            (0.0, 1_100.0),
            (300.0, -900.0),
        ] {
            let origin = ((town.center + DVec2::new(dx, dy)) / 512.0).floor() * 512.0;
            for trees in [false, true] {
                for s in plants(world, &sites, origin, 512.0, trees) {
                    let xy = origin + s.pos.truncate().as_dvec2();
                    let ground = crate::shadesmar::ground_z(world, xy) as f32;
                    assert!(ground > 3.0, "a plant among the beads at {xy}");
                    assert!((s.pos.z - s.half.z - ground).abs() < 0.3, "{xy}");
                    assert!(xy.distance(town.center) > town.clear_m - 2.0);
                    count += 1;
                }
            }
        }
        assert!(count > 500, "{count}");
    }
}
