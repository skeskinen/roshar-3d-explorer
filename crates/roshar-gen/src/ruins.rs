//! Ruins of no name: what is left of the people of Aimia, and of old Natanatan in the Unclaimed Hills. All invented.
//! Halls with columns, streets of houses without roofs, watch towers with a wall around them, and rings of standing
//! stones. Everything fell to the west, away from the storms, and crem has filled the corners.

use std::f32::consts::{FRAC_PI_2, TAU};

use glam::{DVec2, Quat, Vec2};
use roshar_pack::{Biome, Material, Shape, Solid, WorldPack};

use crate::{
    geology::{EmitArea, geo_sample},
    habitation::town_radius_m,
    noise::{hash2, splitmix64, u64_to_f32},
};

/// Nothing of a ruin is farther from its middle.
const REACH_M: f64 = 48.0;
const STONE: Material = Material::DarkAshlar;
const RUBBLE: Material = Material::FieldStone;

struct Site {
    pos: DVec2,
    seed: u64,
    /// Of old Natanatan. The others are Aimian.
    natan: bool,
}

/// Those with their middle between two corners.
fn sites(world: &WorldPack, low: DVec2, high: DVec2) -> Vec<Site> {
    let mut found = Vec::new();
    for (natan, cell_m, salt, share) in [
        (false, 900.0, 0xA141_A001, 0.28),
        (true, 1_800.0, 0x4A7A_4001, 0.24),
    ] {
        let cell = |p: DVec2| (p / cell_m).floor().as_i64vec2();
        let (a, b) = (cell(low), cell(high));
        for (x, y) in (a.y..=b.y).flat_map(|y| (a.x..=b.x).map(move |x| (x, y))) {
            let seed = hash2(world.seed ^ salt, x, y);
            if u64_to_f32(seed) > share {
                continue;
            }
            let more = |k: u64| 0.2 + 0.6 * u64_to_f32(splitmix64(seed ^ k)) as f64;
            let pos = (DVec2::new(x as f64, y as f64) + DVec2::new(more(1), more(2))) * cell_m;
            if pos.cmplt(low).any() || pos.cmpgt(high).any() {
                continue;
            }
            let g = geo_sample(world, pos);
            let (home, steepest) = if natan {
                (Biome::StormBarrens, 0.14)
            } else {
                (Biome::AimianRuins, 0.24)
            };
            if g.is_water || g.height < 4.0 || g.slope > steepest || g.biome != home {
                continue;
            }
            let taken = (world.settlements.iter())
                .any(|s| pos.distance(s.pos) < town_radius_m(world, s) as f64 + 300.0)
                || (world.all_spots()).any(|s| pos.distance(s.center) < s.radius_m as f64 + 120.0);
            let level = || {
                (0..8).all(|k| {
                    let p = pos + DVec2::from_angle(k as f64 * 0.785) * REACH_M;
                    (geo_sample(world, p).height - g.height).abs() < 11.0
                })
            };
            if !taken && level() {
                found.push(Site { pos, seed, natan });
            }
        }
    }
    found
}

/// Where the ruins between two corners are.
pub fn ruins(world: &WorldPack, low: DVec2, high: DVec2) -> Vec<DVec2> {
    let all = sites(world, low, high);
    all.into_iter().map(|s| s.pos).collect()
}

pub(crate) fn emit(
    world: &WorldPack,
    node: EmitArea,
    ground: &mut dyn FnMut(DVec2) -> f32,
    out: &mut Vec<Solid>,
) {
    if node.lod < 7 {
        return;
    }
    let (low, high) = (node.origin_m(), node.origin_m() + node.size_m());
    for site in sites(world, low - REACH_M, high + REACH_M) {
        let mut ruin = Ruin {
            node,
            pos: site.pos,
            turn: Vec2::from_angle(u64_to_f32(splitmix64(site.seed ^ 3)) * TAU),
            roll: splitmix64(site.seed ^ 4),
            tint: if site.natan {
                [0.98, 1.02, 1.10]
            } else {
                [1.02, 1.04, 0.98]
            },
            ground,
            out,
        };
        match (splitmix64(site.seed ^ 5) % 4, site.natan) {
            (0, _) => ruin.hall(),
            (1, _) => ruin.street(),
            (2, _) | (3, false) => ruin.watch(),
            _ => ruin.stones(),
        }
        ruin.crumbs();
    }
}

struct Ruin<'a> {
    node: EmitArea,
    pos: DVec2,
    /// Which way its own x axis points.
    turn: Vec2,
    roll: u64,
    tint: [f32; 3],
    ground: &'a mut dyn FnMut(DVec2) -> f32,
    out: &'a mut Vec<Solid>,
}

impl Ruin<'_> {
    fn unit(&mut self) -> f32 {
        self.roll = splitmix64(self.roll);
        u64_to_f32(self.roll)
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }

    /// One piece, between two heights above the ground there. `lean` tips it to the west.
    #[allow(clippy::too_many_arguments)]
    fn put(
        &mut self,
        p: Vec2,
        yaw: f32,
        half: Vec2,
        (from, to): (f32, f32),
        lean: f32,
        shape: Shape,
        material: Material,
        min_lod: u8,
    ) {
        let tone = 0.88 + 0.2 * self.unit();
        let at = self.pos + self.turn.rotate(p).as_dvec2();
        if min_lod > self.node.lod || !self.node.contains(at) {
            return;
        }
        let z = (self.ground)(at);
        let local = (at - self.node.origin_m()).as_vec2();
        self.out.push(Solid {
            pos: local.extend(z + (from + to) * 0.5),
            rot: Quat::from_rotation_y(-lean) * Quat::from_rotation_z(self.turn.to_angle() + yaw),
            half: half.extend((to - from) * 0.5),
            shape,
            material,
            tint: self.tint.map(|c| c * tone),
            min_lod,
        });
    }

    /// A wall from `a` to `b`, each stretch as high as time has left it.
    fn wall(&mut self, a: Vec2, b: Vec2, high: f32, thick: f32) {
        let n = (a.distance(b) / 2.1).ceil().max(1.0);
        let along = (b - a) / n;
        let mut left = self.range(0.3, 1.0);
        for i in 0..n as usize {
            left = (left + self.range(-0.26, 0.22)).clamp(0.04, 1.0);
            if left < 0.13 {
                continue;
            }
            let half = Vec2::new(along.length() * 0.5 + 0.02, thick * 0.5);
            let middle = a + along * (i as f32 + 0.5);
            let top = high * left;
            self.put(
                middle,
                along.to_angle(),
                half,
                (-1.6, top),
                0.0,
                Shape::Box,
                STONE,
                7,
            );
        }
    }

    /// A column, or what is left of it, on its foot.
    fn column(&mut self, p: Vec2, high: f32) {
        let left = self.range(0.12, 1.0);
        self.put(
            p,
            0.0,
            Vec2::splat(0.95),
            (-0.8, 0.45),
            0.0,
            Shape::Box,
            STONE,
            9,
        );
        let (shaft, lean) = (Vec2::splat(0.62), self.range(0.0, 0.05));
        let top = high * left;
        self.put(p, 0.0, shaft, (-1.0, top), lean, Shape::Cylinder, STONE, 8);
        if left > 0.93 {
            self.put(
                p,
                0.0,
                Vec2::splat(0.9),
                (top, top + 0.5),
                0.0,
                Shape::Box,
                STONE,
                9,
            );
        }
    }

    fn hall(&mut self) {
        let (x, y) = (self.range(13.0, 18.0), self.range(8.0, 10.5));
        let high = self.range(6.5, 9.0);
        let floor = Vec2::new(x + 2.6, y + 2.6);
        self.put(
            Vec2::ZERO,
            0.0,
            floor,
            (-2.6, 0.28),
            0.0,
            Shape::Box,
            RUBBLE,
            7,
        );
        // Long walls with a gap for the gate in the one, the short sides, and a round end.
        self.wall(Vec2::new(-x, y), Vec2::new(x, y), high, 1.5);
        self.wall(Vec2::new(-x, -y), Vec2::new(-3.0, -y), high, 1.5);
        self.wall(Vec2::new(3.0, -y), Vec2::new(x, -y), high, 1.5);
        self.wall(Vec2::new(-x, -y), Vec2::new(-x, y), high, 1.5);
        for k in 0..7 {
            let at = |k: i32| Vec2::from_angle((k as f32 / 7.0 - 0.5) * FRAC_PI_2 * 2.0) * y;
            let out = Vec2::new(x, 0.0);
            self.wall(out + at(k), out + at(k + 1), high * 0.9, 1.4);
        }
        self.gate(Vec2::new(0.0, -y), 0.0, high * 0.62);
        let n = (x / 2.6) as i32;
        for i in -n / 2..=n / 2 {
            for side in [-1.0, 1.0] {
                self.column(Vec2::new(i as f32 * 4.6, side * y * 0.48), high * 0.95);
            }
        }
    }

    /// An arch between two posts.
    fn gate(&mut self, p: Vec2, yaw: f32, high: f32) {
        let along = Vec2::from_angle(yaw);
        for side in [-1.0, 1.0] {
            let post = p + along * side * 2.9;
            self.put(
                post,
                yaw,
                Vec2::new(0.9, 1.1),
                (-1.5, high + 1.6),
                0.0,
                Shape::Box,
                STONE,
                7,
            );
        }
        let over = Vec2::new(2.1, 0.8);
        self.put(
            p,
            yaw,
            over,
            (high - 2.0, high + 0.7),
            0.0,
            Shape::Arch,
            STONE,
            7,
        );
        self.put(
            p,
            yaw,
            over,
            (high + 0.6, high + 1.5),
            0.0,
            Shape::Box,
            STONE,
            7,
        );
    }

    /// Two rows of houses, of which the walls stand.
    fn street(&mut self) {
        self.put(
            Vec2::ZERO,
            0.0,
            Vec2::new(34.0, 2.6),
            (-0.5, 0.07),
            0.0,
            Shape::Box,
            RUBBLE,
            8,
        );
        for side in [-1.0f32, 1.0] {
            let mut x = -34.0;
            while x < 28.0 {
                let (wide, deep) = (self.range(8.0, 12.0), self.range(8.0, 11.0));
                if self.unit() < 0.2 {
                    x += wide * 0.7;
                    continue;
                }
                let high = if self.unit() < 0.3 { 6.4 } else { 3.6 };
                let (near, far) = (side * 4.6, side * (4.6 + deep));
                let door = x + wide * self.range(0.3, 0.7);
                self.wall(Vec2::new(x, near), Vec2::new(door - 0.7, near), high, 0.8);
                self.wall(
                    Vec2::new(door + 0.7, near),
                    Vec2::new(x + wide, near),
                    high,
                    0.8,
                );
                self.wall(Vec2::new(x, near), Vec2::new(x, far), high, 0.8);
                self.wall(
                    Vec2::new(x + wide, far),
                    Vec2::new(x + wide, near),
                    high,
                    0.8,
                );
                self.wall(Vec2::new(x + wide, far), Vec2::new(x, far), high, 0.8);
                if self.unit() < 0.5 {
                    // A room at the back.
                    let y = near + (far - near) * 0.55;
                    self.wall(
                        Vec2::new(x, y),
                        Vec2::new(x + wide * 0.7, y),
                        high * 0.8,
                        0.6,
                    );
                }
                x += wide + self.range(0.0, 4.0);
            }
        }
        self.gate(Vec2::new(36.0, 0.0), FRAC_PI_2, 5.0);
    }

    /// A tower that broke off slanting, and a wall around its yard.
    fn watch(&mut self) {
        let (r, high) = (self.range(4.6, 6.2), self.range(15.0, 24.0));
        let whole = self.range(0.0, TAU);
        const SIDES: usize = 18;
        for i in 0..SIDES {
            let a = i as f32 / SIDES as f32 * TAU;
            let left = 0.56 + 0.44 * (a - whole).cos() + self.range(-0.08, 0.08);
            let stone = Vec2::new(r * 0.182, 0.65);
            // The door is on the low side.
            let door = i == SIDES / 2;
            let from = if door { 2.7 } else { -2.0 };
            let top = (high * left).max(if door { 3.6 } else { 1.0 });
            let p = Vec2::from_angle(a + whole + 0.17) * r;
            self.put(
                p,
                a + whole + 0.17 + FRAC_PI_2,
                stone,
                (from, top),
                0.0,
                Shape::Box,
                STONE,
                7,
            );
        }
        let yard = self.range(17.0, 25.0);
        let mut last = Vec2::from_angle(whole) * yard;
        for i in 1..=12 {
            let next = Vec2::from_angle(whole + i as f32 / 12.0 * TAU) * yard;
            if i == 6 {
                let middle = (last + next) * 0.5;
                self.gate(middle, (next - last).to_angle(), 4.2);
            } else {
                self.wall(last, next, 4.6, 1.3);
            }
            last = next;
        }
        // A shed against the wall.
        let (u, v) = (
            Vec2::from_angle(whole + 1.3),
            Vec2::from_angle(whole + 1.3 + FRAC_PI_2),
        );
        for side in [-4.0, 4.0] {
            self.wall(
                u * (yard - 0.6) + v * side,
                u * (yard - 7.0) + v * side,
                3.2,
                0.7,
            );
        }
        self.wall(
            u * (yard - 7.0) - v * 4.0,
            u * (yard - 7.0) + v * 1.6,
            3.2,
            0.7,
        );
    }

    /// Two rings of tall stones around a stepped mound.
    fn stones(&mut self) {
        for (half, up) in [(8.5, 0.7), (6.4, 1.5), (4.2, 2.3)] {
            let half = Vec2::splat(half);
            self.put(
                Vec2::ZERO,
                0.0,
                half,
                (-2.4, up),
                0.0,
                Shape::Box,
                RUBBLE,
                7,
            );
        }
        self.put(
            Vec2::ZERO,
            0.4,
            Vec2::new(1.3, 0.8),
            (1.5, 8.5),
            0.03,
            Shape::Box,
            STONE,
            7,
        );
        for (r, n, high) in [(15.0, 9, 5.6), (27.0, 16, 3.8)] {
            for i in 0..n {
                let a = i as f32 / n as f32 * TAU + self.range(-0.04, 0.04);
                let p = Vec2::from_angle(a) * r;
                let half = Vec2::new(self.range(0.7, 1.1), self.range(0.35, 0.55));
                if self.unit() < 0.2 {
                    // Fallen.
                    let flat = Vec2::new(high * 0.5, half.x);
                    self.put(p, a, flat, (-0.4, 0.6), 0.0, Shape::Box, STONE, 8);
                    continue;
                }
                let (up, lean) = (high * self.range(0.6, 1.0), self.range(0.0, 0.14));
                self.put(
                    p,
                    a + FRAC_PI_2,
                    half,
                    (-1.2, up),
                    lean,
                    Shape::Box,
                    STONE,
                    7,
                );
            }
        }
    }

    /// What has fallen from the walls, more of it on the lee side.
    fn crumbs(&mut self) {
        // West in the ruin's own directions.
        let west = Vec2::new(-self.turn.x, self.turn.y);
        for i in 0..46 {
            let a = self.range(0.0, TAU);
            let p = Vec2::from_angle(a) * self.range(5.0, 30.0) + west * 5.0;
            let r = if i < 6 {
                self.range(1.2, 2.2)
            } else {
                self.range(0.3, 1.0)
            };
            let half = Vec2::new(r, r * self.range(0.6, 1.0));
            let (top, turn) = (r * self.range(0.5, 1.0), self.range(0.0, TAU));
            let lod = if i < 6 { 8 } else { 10 };
            self.put(
                p,
                turn,
                half,
                (-0.35 * r, top),
                0.0,
                Shape::Rock,
                RUBBLE,
                lod,
            );
        }
    }
}
