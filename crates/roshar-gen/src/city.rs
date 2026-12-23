//! Cities built after a map (`CityPlan`): touching town houses along every traced block, windblades,
//! the city wall on its crown of rock, landmarks, and the farms outside the gates.
//!
//! Everything is laid out once per world, on the finished ground, and handed out to object cells.

use std::collections::HashSet;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;

use glam::{DVec2, Quat, Vec2, Vec3};
use roshar_pack::{CityPlan, Material, Shape, Solid, WorldPack, polygon_distance};

use crate::geology::{EmitArea, geo_sample};
use crate::noise::{hash2, splitmix64, u64_to_f32};
use crate::sample_height;

/// Raster of the ground inside the walls.
const CELL_M: f32 = 2.0;
/// Bare ground kept open in front of the wall.
const GLACIS_M: f32 = 26.0;
const WALL_HEIGHT_M: f32 = 19.0;
const WALL_HALF_M: f32 = 2.6;
/// How far the houses of a block reach into the streets of the map.
const STREET_TRIM_M: f32 = 2.6;
const STOREY_M: f32 = 3.3;
/// How far roadside houses and farms spread from the wall.
const OUTSKIRTS_M: f32 = 3_000.0;
/// Clearings around the buildings outside.
const YARD_CELL_M: f32 = 8.0;

const KHOLIN_BLUE: [f32; 3] = [0.10, 0.20, 0.62];
const PALE: [f32; 3] = [0.94, 0.92, 0.88];

/// Ground of a city at one place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CityGround {
    Outside,
    Street,
    Yard,
    Park,
    /// In front of the wall.
    Glacis,
    /// Around a house outside the wall.
    Farmyard,
}

pub(crate) struct City {
    pub plan: CityPlan,
    /// From the centre to the farthest point of the wall.
    pub radius_m: f32,
    min: Vec2,
    cols: usize,
    raster: Vec<CityGround>,
    built: OnceLock<Built>,
}

#[derive(Default)]
struct Built {
    /// With `pos.xy` relative to the centre and `z` absolute.
    solids: Vec<Solid>,
    yards: HashSet<(i32, i32)>,
}

impl City {
    pub fn new(plan: &CityPlan) -> Self {
        let pad = Vec2::splat(GLACIS_M + 4.0);
        let min = plan.wall.iter().copied().reduce(Vec2::min).unwrap() - pad;
        let max = plan.wall.iter().copied().reduce(Vec2::max).unwrap() + pad;
        let size = ((max - min) / CELL_M).ceil().as_uvec2();
        let cols = size.x as usize;
        let mut city = Self {
            plan: plan.clone(),
            radius_m: plan.wall.iter().map(|p| p.length()).fold(0.0, f32::max),
            min,
            cols,
            raster: vec![CityGround::Outside; cols * size.y as usize],
            built: OnceLock::new(),
        };
        for i in 0..city.raster.len() {
            let p = min + (Vec2::new((i % cols) as f32, (i / cols) as f32) + 0.5) * CELL_M;
            let d = polygon_distance(&plan.wall, p);
            city.raster[i] = match d {
                d if d < WALL_HALF_M => CityGround::Street,
                d if d < GLACIS_M => CityGround::Glacis,
                _ => CityGround::Outside,
            };
        }
        for (areas, kind) in [
            (&plan.blocks, CityGround::Yard),
            (&plan.parks, CityGround::Park),
        ] {
            areas.iter().for_each(|a| city.fill(a, kind));
        }
        city
    }

    fn fill(&mut self, area: &[Vec2], kind: CityGround) {
        let cell = |p: Vec2| ((p - self.min) / CELL_M).max(Vec2::ZERO).as_uvec2();
        let lo = cell(area.iter().copied().reduce(Vec2::min).unwrap());
        let hi = cell(area.iter().copied().reduce(Vec2::max).unwrap());
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let p = self.min + (Vec2::new(x as f32, y as f32) + 0.5) * CELL_M;
                let i = y as usize * self.cols + x as usize;
                if i < self.raster.len() && polygon_distance(area, p) < 0.0 {
                    self.raster[i] = kind;
                }
            }
        }
    }

    fn within(&self, p: DVec2) -> CityGround {
        let q = ((p - self.plan.center).as_vec2() - self.min) / CELL_M;
        if q.x < 0.0 || q.y < 0.0 || q.x as usize >= self.cols {
            return CityGround::Outside;
        }
        let i = q.y as usize * self.cols + q.x as usize;
        *self.raster.get(i).unwrap_or(&CityGround::Outside)
    }

    pub fn ground(&self, world: &WorldPack, p: DVec2) -> CityGround {
        let rel = (p - self.plan.center).as_vec2();
        if rel.length() > self.radius_m + OUTSKIRTS_M + 50.0 {
            return CityGround::Outside;
        }
        match self.within(p) {
            CityGround::Outside if self.built(world).yards.contains(&yard_cell(rel)) => {
                CityGround::Farmyard
            }
            g => g,
        }
    }

    fn built(&self, world: &WorldPack) -> &Built {
        self.built.get_or_init(|| Builder::new(world, self).build())
    }

    /// The solids of `node` with `min_lod <= node.lod`, relative to its origin.
    pub fn emit(&self, world: &WorldPack, node: EmitArea, out: &mut Vec<Solid>) {
        let to_node = self.plan.center - node.origin_m();
        for s in &self.built(world).solids {
            let p = to_node + s.pos.truncate().as_dvec2();
            let inside = p.min_element() >= 0.0 && p.max_element() < node.size_m();
            if inside && s.min_lod <= node.lod {
                out.push(Solid {
                    pos: p.as_vec2().extend(s.pos.z),
                    ..*s
                });
            }
        }
    }
}

fn yard_cell(rel: Vec2) -> (i32, i32) {
    let c = (rel / YARD_CELL_M).floor().as_ivec2();
    (c.x, c.y)
}

/// A rectangle on the ground: a house lot, with its street side towards local -y.
#[derive(Clone, Copy)]
struct Lot {
    c: Vec2,
    half: Vec2,
    yaw: f32,
}

impl Lot {
    fn corners(&self) -> [Vec2; 4] {
        let (x, y) = (
            Vec2::from_angle(self.yaw),
            Vec2::from_angle(self.yaw).perp(),
        );
        let (x, y) = (x * self.half.x, y * self.half.y);
        [
            self.c - x - y,
            self.c + x - y,
            self.c + x + y,
            self.c - x + y,
        ]
    }

    fn overlaps(&self, o: &Lot) -> bool {
        if self.c.distance_squared(o.c) > (self.half.length() + o.half.length()).powi(2) {
            return false;
        }
        let (a, b) = (self.corners(), o.corners());
        [self.yaw, self.yaw + FRAC_PI_2, o.yaw, o.yaw + FRAC_PI_2]
            .into_iter()
            .all(|yaw| {
                let axis = Vec2::from_angle(yaw);
                let span = |c: &[Vec2; 4]| {
                    c.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
                        (lo.min(p.dot(axis)), hi.max(p.dot(axis)))
                    })
                };
                let ((a0, a1), (b0, b1)) = (span(&a), span(&b));
                a0 < b1 - 0.1 && b0 < a1 - 0.1
            })
    }
}

/// Deterministic numbers for one object.
struct Dice(u64);

impl Dice {
    fn at(world: &WorldPack, p: Vec2, salt: u64) -> Self {
        let q = (p * 8.0).round();
        Self(hash2(world.seed ^ salt, q.x as i64, q.y as i64))
    }
    fn unit(&mut self) -> f32 {
        self.0 = splitmix64(self.0);
        u64_to_f32(self.0)
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[((self.unit() * from.len() as f32) as usize).min(from.len() - 1)]
    }
}

struct Builder<'a> {
    world: &'a WorldPack,
    city: &'a City,
    out: Built,
}

impl<'a> Builder<'a> {
    fn new(world: &'a WorldPack, city: &'a City) -> Self {
        Self {
            world,
            city,
            out: Built::default(),
        }
    }

    fn build(mut self) -> Built {
        self.windblades();
        self.wall();
        self.houses();
        self.temples();
        self.palace();
        self.monastery();
        self.squares();
        self.outskirts();
        self.out
    }

    fn z(&self, p: Vec2) -> f32 {
        sample_height(self.world, self.city.plan.center + p.as_dvec2())
    }

    /// Lowest and highest ground under a lot.
    fn span(&self, lot: &Lot) -> (f32, f32) {
        let zs = lot.corners().map(|p| self.z(p));
        let mid = self.z(lot.c);
        (
            zs.into_iter().fold(mid, f32::min),
            zs.into_iter().fold(mid, f32::max),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn put(
        &mut self,
        pos: Vec3,
        rot: Quat,
        half: Vec3,
        shape: Shape,
        material: Material,
        tint: [f32; 3],
        min_lod: u8,
    ) {
        self.out.solids.push(Solid {
            pos,
            rot,
            half,
            shape,
            material,
            tint,
            min_lod,
        });
    }

    /// Upright round body from `z0` to `z1`.
    #[allow(clippy::too_many_arguments)]
    fn column(
        &mut self,
        p: Vec2,
        z0: f32,
        z1: f32,
        (r0, r1): (f32, f32),
        material: Material,
        tint: [f32; 3],
        min_lod: u8,
    ) {
        self.put(
            p.extend((z0 + z1) * 0.5),
            Quat::IDENTITY,
            Vec3::new(r0, r1, (z1 - z0) * 0.5),
            Shape::Cylinder,
            material,
            tint,
            min_lod,
        );
    }

    /// Body on a lot from `z0` to `z1`.
    #[allow(clippy::too_many_arguments)]
    fn block(
        &mut self,
        lot: Lot,
        z0: f32,
        z1: f32,
        shape: Shape,
        material: Material,
        tint: [f32; 3],
        min_lod: u8,
    ) {
        self.put(
            lot.c.extend((z0 + z1) * 0.5),
            Quat::from_rotation_z(lot.yaw),
            lot.half.extend((z1 - z0) * 0.5),
            shape,
            material,
            tint,
            min_lod,
        );
    }

    /// Slab whose top edge runs from `a` to `b`, reaching `depth` down from there.
    #[allow(clippy::too_many_arguments)]
    fn sloped(
        &mut self,
        a: Vec3,
        b: Vec3,
        half_thick: f32,
        depth: f32,
        shape: Shape,
        material: Material,
        tint: [f32; 3],
        min_lod: u8,
    ) {
        let d = b - a;
        let flat = d.truncate();
        let rot = Quat::from_rotation_z(flat.y.atan2(flat.x))
            * Quat::from_rotation_y(-d.z.atan2(flat.length()));
        let up = rot * Vec3::Z;
        self.put(
            (a + b) * 0.5 - up * (depth * 0.5),
            rot,
            Vec3::new(d.length() * 0.5 + 0.25, half_thick, depth * 0.5),
            shape,
            material,
            tint,
            min_lod,
        );
    }

    fn windblades(&mut self) {
        for blade in &self.city.plan.windblades {
            let line = curve(&blade.crest, 4.5);
            let n = line.len() - 1;
            let ground: Vec<f32> = line.iter().map(|&p| self.z(p)).collect();
            let shape = |i: usize| (i as f32 / n as f32 * TAU * 0.5).sin().max(0.0).powf(0.65);
            // The foot follows the hill, the crest only its broad outline.
            let crest = |i: usize| {
                let near = &ground[i.saturating_sub(2)..(i + 3).min(n + 1)];
                let mean = near.iter().sum::<f32>() / near.len() as f32;
                line[i].extend(mean + blade.height_m * shape(i))
            };
            for i in 0..n {
                let (a, b) = (crest(i), crest(i + 1));
                let depth = a.z.max(b.z) - ground[i].min(ground[i + 1]) + 6.0;
                let grown = 0.5 * (shape(i) + shape(i + 1));
                self.sloped(
                    a,
                    b,
                    blade.half_m * (0.3 + 0.7 * grown),
                    depth,
                    Shape::Fin,
                    Material::Strata,
                    [1.0; 3],
                    3,
                );
            }
        }
    }

    /// The wall fills the gaps between the outer windblades up to one height.
    fn wall(&mut self) {
        let plan = &self.city.plan;
        const PIECE_M: f32 = 18.0;
        const GATE_HALF_M: f32 = 8.0;
        let stone = [0.80, 0.77, 0.73];
        let ring = Ring::new(&plan.wall);
        let mut gates: Vec<f32> = plan.gates.iter().map(|&g| ring.nearest(g)).collect();
        gates.sort_by(f32::total_cmp);
        let mut index = 0;
        for (k, &from) in gates.iter().enumerate() {
            let to = match gates.get(k + 1) {
                Some(&g) => g,
                None => gates[0] + ring.length(),
            };
            let (s0, s1) = (from + GATE_HALF_M, to - GATE_HALF_M);
            let n = ((s1 - s0) / PIECE_M).ceil().max(1.0) as usize;
            let at = |i: usize| s0 + (s1 - s0) * i as f32 / n as f32;
            let line: Vec<Vec2> = (0..=n).map(|i| ring.at(at(i))).collect();
            let ground: Vec<f32> = line.iter().map(|&p| self.z(p)).collect();
            let top: Vec<Vec3> = (0..=n)
                .map(|i| {
                    let near = &ground[i.saturating_sub(3)..(i + 4).min(n + 1)];
                    let mean = near.iter().sum::<f32>() / near.len() as f32;
                    line[i].extend(mean.max(ground[i] - 3.0) + WALL_HEIGHT_M)
                })
                .collect();
            for i in 0..n {
                let (a, b) = (top[i], top[i + 1]);
                let foot = ground[i].min(ground[i + 1]);
                let depth = a.z.max(b.z) - foot + 4.0;
                self.sloped(
                    a,
                    b,
                    WALL_HALF_M,
                    depth,
                    Shape::Box,
                    Material::CremStone,
                    stone,
                    4,
                );
                let rise = Vec3::Z * 1.9;
                self.sloped(
                    a + rise,
                    b + rise,
                    WALL_HALF_M + 0.25,
                    2.0,
                    Shape::Battlement,
                    Material::CremStone,
                    stone,
                    9,
                );
                // Clockwise course: the outside is on the left.
                let out = (line[i + 1] - line[i]).normalize().perp() * (WALL_HALF_M + 0.6);
                let crown = |j: usize| {
                    let wave = (at(j) / 175.0 * TAU * 0.5).sin().abs();
                    (line[j] + out).extend(ground[j] + 2.5 + 13.5 * wave.powf(1.6))
                };
                let (c, d) = (crown(i), crown(i + 1));
                self.sloped(
                    c,
                    d,
                    4.2,
                    c.z.max(d.z) - foot + 4.0,
                    Shape::Fin,
                    Material::Strata,
                    [1.0; 3],
                    5,
                );
                // A guard tower every three hundred feet.
                index += 1;
                if index % 5 == 0 {
                    self.tower(line[i], foot - 3.0, a.z + 7.0, 5.2, stone);
                }
            }
        }
        for &s in &gates {
            self.gate(ring.at(s), ring.at(s + 4.0) - ring.at(s - 4.0), stone);
        }
    }

    fn tower(&mut self, p: Vec2, z0: f32, z1: f32, r: f32, tint: [f32; 3]) {
        self.column(p, z0, z1, (r * 1.08, r), Material::CremStone, tint, 4);
        let crown = (r + 0.7, r + 0.7);
        self.column(p, z1, z1 + 1.5, crown, Material::CremStone, tint, 6);
        self.column(
            p,
            z1 + 1.5,
            z1 + 6.5,
            (r + 0.2, 0.05),
            Material::StormRoof,
            [0.62, 0.72, 0.95],
            5,
        );
    }

    fn gate(&mut self, p: Vec2, along: Vec2, stone: [f32; 3]) {
        let x = along.normalize();
        let yaw = x.y.atan2(x.x);
        let out = x.perp();
        let sides = [-1.0f32, 1.0];
        let zs = sides.map(|s| self.z(p + x * s * 10.0));
        let ground = self.z(p);
        let top = zs[0].max(zs[1]).max(ground) + WALL_HEIGHT_M;
        for (s, z) in sides.into_iter().zip(zs) {
            self.tower(p + x * s * 11.0, z - 4.0, top + 6.0, 6.4, stone);
            // Banner of the house, and a leaf of the open gate.
            let banner = Lot {
                c: p + x * s * 11.0 + out * 7.1,
                half: Vec2::new(1.5, 0.08),
                yaw,
            };
            self.block(
                banner,
                top - 11.0,
                top + 1.0,
                Shape::Box,
                Material::Canvas,
                KHOLIN_BLUE,
                8,
            );
            let leaf = Lot {
                c: p + x * s * 4.9 - out * 5.6,
                half: Vec2::new(0.3, 2.6),
                yaw,
            };
            self.block(
                leaf,
                ground - 0.5,
                ground + 9.0,
                Shape::Box,
                Material::Timber,
                [0.8; 3],
                8,
            );
        }
        let arch = Lot {
            c: p,
            half: Vec2::new(10.0, 3.6),
            yaw,
        };
        self.block(
            arch,
            ground + 10.0,
            top + 2.0,
            Shape::Box,
            Material::CremStone,
            stone,
            5,
        );
        let walk = Lot {
            half: Vec2::new(8.0, 3.9),
            ..arch
        };
        self.block(
            walk,
            top + 2.0,
            top + 4.0,
            Shape::Battlement,
            Material::CremStone,
            stone,
            8,
        );
    }

    /// Whether a lot keeps clear of windblades, temples, levelled ground and the wall.
    fn free(&self, lot: &Lot) -> bool {
        let plan = &self.city.plan;
        let corners = lot.corners();
        let blade = plan.windblades.iter().any(|b| {
            b.crest.windows(2).any(|s| {
                corners
                    .iter()
                    .any(|&p| segment_distance(p, s[0], s[1]) < b.half_m * 0.85)
            })
        });
        let temple = (plan.temples.iter())
            .any(|t| corners.iter().any(|p| p.distance(t.truncate()) < t.z + 3.0));
        let level = self.world.spots.iter().any(|sp| {
            let to = (plan.center - sp.center).as_vec2();
            to.length() < 6_000.0
                && (sp.flatten.iter()).any(|f| corners.iter().any(|&p| f.weight(to + p) > 0.3))
        });
        !(blade || temple || level)
            && corners
                .iter()
                .all(|&p| polygon_distance(&plan.wall, p) < -8.0)
    }

    /// Rows of touching houses along the streets around every block, then sheds and back houses.
    fn houses(&mut self) {
        // The map draws streets wider than they are.
        let blocks: Vec<Vec<Vec2>> = (self.city.plan.blocks.iter())
            .map(|b| grown(b, STREET_TRIM_M))
            .collect();
        self.houses_by_the_wall(&blocks);
        for block in &blocks {
            let mut lots: Vec<Lot> = Vec::new();
            let sides: Vec<(Vec2, Vec2)> = (0..block.len())
                .map(|i| (block[i], block[(i + 1) % block.len()]))
                .collect();
            let area = 0.5 * sides.iter().map(|(a, b)| a.perp_dot(*b)).sum::<f32>();
            let round = sides.iter().map(|(a, b)| a.distance(*b)).sum::<f32>();
            let depth = (1.8 * area / round).clamp(5.5, 10.5);
            let fits = |lot: &Lot, lots: &[Lot]| {
                (lot.corners().iter()).all(|&p| polygon_distance(block, p) < 0.45)
                    && !lots.iter().any(|o| o.overlaps(lot))
            };
            for &(a, b) in &sides {
                let len = a.distance(b);
                let x = (b - a) / len.max(0.01);
                let yaw = x.y.atan2(x.x);
                let mut s = 0.0;
                'row: while s < len - 4.5 {
                    let mut dice = Dice::at(self.world, a + x * s, 0x4B01);
                    let wide = dice.range(6.2, 11.0);
                    for w in [wide, 5.4] {
                        for d in [depth, depth * 0.7] {
                            let lot = Lot {
                                c: a + x * (s + w * 0.5) + x.perp() * (d * 0.5 + 0.2),
                                half: Vec2::new(w, d) * 0.5,
                                yaw,
                            };
                            if s + w <= len + 0.4 && fits(&lot, &lots) && self.free(&lot) {
                                lots.push(lot);
                                s += w;
                                continue 'row;
                            }
                        }
                    }
                    s += 1.0;
                }
            }
            let rows = lots.len();
            // A lone house is all that a park or palace left of its block.
            if rows < 3 {
                continue;
            }
            // Buildings in the yards behind.
            let lo = block.iter().copied().reduce(Vec2::min).unwrap();
            let hi = block.iter().copied().reduce(Vec2::max).unwrap();
            let longest = (sides.iter())
                .max_by(|p, q| p.0.distance(p.1).total_cmp(&q.0.distance(q.1)))
                .unwrap();
            let x = longest.1 - longest.0;
            let n = ((hi - lo) / 6.0).ceil().as_uvec2();
            for i in 0..n.x * n.y {
                let p = lo + Vec2::new((i % n.x) as f32 + 0.5, (i / n.x) as f32 + 0.5) * 6.0;
                let mut dice = Dice::at(self.world, p, 0x4B02);
                let lot = Lot {
                    c: p,
                    half: Vec2::new(dice.range(2.6, 5.5), dice.range(2.4, 4.0)),
                    yaw: x.y.atan2(x.x),
                };
                if dice.unit() < 0.7 && fits(&lot, &lots) && self.free(&lot) {
                    lots.push(lot);
                }
            }
            for (i, lot) in lots.iter().enumerate() {
                let mut dice = Dice::at(self.world, lot.c, 0x4B03);
                let storeys = match dice.unit() {
                    _ if i >= rows => 1 + (dice.unit() < 0.4) as u32,
                    r if r < 0.16 => 2,
                    r if r < 0.80 => 3,
                    _ => 4,
                };
                self.house(*lot, storeys, &mut dice);
            }
        }
    }

    /// The tracing misses some blocks, most of them in the shadow of the wall. Fill the gaps with
    /// double rows of houses that follow it.
    fn houses_by_the_wall(&mut self, blocks: &[Vec<Vec2>]) {
        const DEPTH_M: f32 = 9.0;
        let ring = Ring::new(&self.city.plan.wall);
        let gates: Vec<f32> = (self.city.plan.gates.iter())
            .map(|&g| ring.nearest(g))
            .collect();
        let circles: Vec<(Vec2, f32)> = (blocks.iter())
            .map(|b| {
                let c = b.iter().sum::<Vec2>() / b.len() as f32;
                (c, b.iter().map(|p| p.distance(c)).fold(0.0, f32::max))
            })
            .collect();
        let mut lots: Vec<Lot> = Vec::new();
        for row in 0..40 {
            // Open ground inside the city is left wider.
            let street = if row < 12 { 5.5 } else { 9.0 };
            // Street, two rows back to back, street.
            let off = 14.0 + (row / 2) as f32 * 27.0 + (row % 2) as f32 * DEPTH_M;
            let mut s = 0.0;
            while s < ring.length() {
                let along = (ring.at(s + 6.0) - ring.at(s - 6.0)).normalize_or(Vec2::X);
                let p = ring.at(s) - along.perp() * (off + DEPTH_M * 0.5);
                let mut dice = Dice::at(self.world, p, 0x4B04);
                let wide = dice.range(6.5, 10.5);
                // The first row of each pair faces the wall.
                let turn = if row % 2 == 0 { TAU * 0.5 } else { 0.0 };
                let lot = Lot {
                    c: p,
                    half: Vec2::new(wide, DEPTH_M) * 0.5,
                    yaw: along.y.atan2(along.x) + turn,
                };
                s += wide;
                let lane = s.rem_euclid(74.0) < 8.0
                    || (gates.iter()).any(|g| {
                        let d = (s - g).rem_euclid(ring.length());
                        d.min(ring.length() - d) < 14.0
                    });
                let near: Vec<&Vec<Vec2>> = (blocks.iter().zip(&circles))
                    .filter(|(_, (c, r))| c.distance(p) < r + 13.0)
                    .map(|(b, _)| b)
                    .collect();
                let far = |p: &Vec2| near.iter().all(|b| polygon_distance(b, *p) > street);
                let parks = &self.city.plan.parks;
                let open = |p: &Vec2| parks.iter().all(|a| polygon_distance(a, *p) > 3.0);
                if lane
                    || !lot.corners().iter().all(|p| far(p) && open(p))
                    || !self.free(&lot)
                    || lots.iter().any(|o| o.overlaps(&lot))
                {
                    continue;
                }
                lots.push(lot);
                let storeys = dice.pick(&[2, 3, 3]);
                self.house(lot, storeys, &mut dice);
            }
        }
    }

    fn house(&mut self, lot: Lot, storeys: u32, dice: &mut Dice) {
        const WALLS: [[f32; 3]; 8] = [
            [0.86, 0.80, 0.70],
            [0.74, 0.66, 0.56],
            [0.92, 0.88, 0.80],
            [0.80, 0.62, 0.46],
            [0.66, 0.62, 0.60],
            [0.88, 0.74, 0.54],
            [0.70, 0.50, 0.40],
            [0.62, 0.66, 0.68],
        ];
        const ROOFS: [[f32; 3]; 6] = [
            [0.72, 0.78, 0.86],
            [0.98, 0.70, 0.54],
            [0.86, 0.78, 0.68],
            [0.62, 0.66, 0.74],
            [1.05, 0.62, 0.44],
            [0.66, 0.78, 0.74],
        ];
        let (lo, hi) = self.span(&lot);
        let floor = lo + (hi - lo) * 0.6;
        let tone = dice.range(0.88, 1.08);
        let wall = dice.pick(&WALLS).map(|c| c * tone);
        let eaves = floor + storeys as f32 * STOREY_M;
        if floor - lo > 0.2 {
            let base = Lot {
                half: lot.half + 0.1,
                ..lot
            };
            self.block(
                base,
                lo - 0.8,
                floor + 0.1,
                Shape::Box,
                Material::FieldStone,
                [0.80, 0.77, 0.72],
                8,
            );
        }
        self.block(lot, floor, eaves, Shape::Box, Material::Facade, wall, 8);
        let over = |by: f32| Lot {
            half: lot.half + by,
            ..lot
        };
        let roof = dice.pick(&ROOFS);
        let narrow = lot.half.x.min(lot.half.y);
        match dice.unit() {
            // Flat, with a stair house or cistern on some.
            r if r < 0.30 => {
                self.block(
                    over(0.25),
                    eaves,
                    eaves + 0.55,
                    Shape::Box,
                    Material::CremStone,
                    wall,
                    8,
                );
                if dice.unit() < 0.5 {
                    let hut = Lot {
                        c: lot.c + Vec2::from_angle(lot.yaw) * lot.half.x * 0.35,
                        half: Vec2::splat(narrow * 0.42),
                        ..lot
                    };
                    self.block(
                        hut,
                        eaves + 0.5,
                        eaves + 2.7,
                        Shape::Box,
                        Material::CremStone,
                        wall,
                        10,
                    );
                }
            }
            r if r < 0.78 => {
                // Ridge along the street, or a gable towards it.
                let turned = r > 0.62;
                let (half, yaw) = if turned {
                    (Vec2::new(lot.half.y, lot.half.x), lot.yaw + FRAC_PI_2)
                } else {
                    (lot.half, lot.yaw)
                };
                let lot = Lot {
                    half: half + Vec2::new(0.05, 0.4),
                    yaw,
                    ..lot
                };
                self.block(
                    lot,
                    eaves,
                    eaves + half.y * dice.range(0.75, 1.15),
                    Shape::GableRoof,
                    Material::StormRoof,
                    roof,
                    8,
                );
            }
            r if r < 0.97 => {
                let (half, yaw) = if lot.half.y > lot.half.x {
                    (Vec2::new(lot.half.y, lot.half.x), lot.yaw + FRAC_PI_2)
                } else {
                    (lot.half, lot.yaw)
                };
                let lot = Lot {
                    half: half + 0.35,
                    yaw,
                    ..lot
                };
                self.block(
                    lot,
                    eaves,
                    eaves + narrow * dice.range(0.7, 1.1),
                    Shape::HipRoof,
                    Material::StormRoof,
                    roof,
                    8,
                );
            }
            _ => {
                self.block(
                    over(0.2),
                    eaves,
                    eaves + 0.5,
                    Shape::Box,
                    Material::CremStone,
                    wall,
                    8,
                );
                let dome = Lot {
                    half: Vec2::splat(narrow * 0.85),
                    ..lot
                };
                self.block(
                    dome,
                    eaves + 0.4,
                    eaves + narrow * 1.5,
                    Shape::Dome,
                    Material::PaleLimestone,
                    wall,
                    8,
                );
            }
        }
        if dice.unit() < 0.45 {
            let chimney = Lot {
                c: lot.c + Vec2::from_angle(lot.yaw) * lot.half.x * 0.7,
                half: Vec2::splat(0.45),
                ..lot
            };
            self.block(
                chimney,
                eaves,
                eaves + narrow + 1.4,
                Shape::Box,
                Material::FieldStone,
                [0.75; 3],
                11,
            );
        }
    }

    /// Round halls behind a ring of columns, under a dome.
    fn temples(&mut self) {
        for t in &self.city.plan.temples {
            self.rotunda(t.truncate(), t.z, t.z * 0.95, 14, [0.90, 0.88, 0.84]);
        }
    }

    fn rotunda(&mut self, p: Vec2, r: f32, height: f32, columns: usize, tint: [f32; 3]) {
        let pad = Lot {
            c: p,
            half: Vec2::splat(r * 0.75),
            yaw: 0.0,
        };
        let (lo, hi) = self.span(&pad);
        let m = Material::PaleLimestone;
        let steps = hi + 1.2;
        self.column(p, lo - 1.5, hi + 0.5, (r + 1.6, r + 1.4), m, tint, 7);
        self.column(p, hi + 0.5, steps, (r + 0.6, r + 0.4), m, tint, 8);
        self.column(p, steps, steps + height, (r * 0.74, r * 0.74), m, tint, 6);
        for i in 0..columns {
            let on = Vec2::from_angle(i as f32 / columns as f32 * TAU) * r * 0.92;
            let thick = r * 0.045 + 0.15;
            self.column(
                p + on,
                steps,
                steps + height,
                (thick * 1.1, thick),
                m,
                tint,
                9,
            );
        }
        let eaves = steps + height;
        self.column(p, eaves, eaves + r * 0.12, (r * 1.02, r * 1.02), m, tint, 7);
        let dome = Lot {
            half: Vec2::splat(r * 0.80),
            ..pad
        };
        self.block(
            dome,
            eaves + r * 0.1,
            eaves + r * 1.25,
            Shape::Dome,
            Material::Bronze,
            [0.90, 0.78, 0.50],
            6,
        );
    }

    /// Row of columns from `a` to `b` carrying a beam.
    fn colonnade(&mut self, a: Vec2, b: Vec2, z0: f32, z1: f32, r: f32, tint: [f32; 3]) {
        let n = (a.distance(b) / (r * 5.5)).round().max(1.0) as usize;
        for i in 0..=n {
            let p = a.lerp(b, i as f32 / n as f32);
            self.column(
                p,
                z0,
                z1,
                (r * 1.12, r * 0.92),
                Material::PaleLimestone,
                tint,
                9,
            );
        }
        let d = b - a;
        let beam = Lot {
            c: (a + b) * 0.5,
            half: Vec2::new(d.length() * 0.5 + r * 1.4, r * 1.4),
            yaw: d.y.atan2(d.x),
        };
        self.block(
            beam,
            z1,
            z1 + r * 2.0,
            Shape::Box,
            Material::PaleLimestone,
            tint,
            7,
        );
    }

    /// "Like a little city unto itself, with bright columns, rotundas, and turrets."
    fn palace(&mut self) {
        let o = PALACE;
        let g = self.z(o);
        let limestone = Material::PaleLimestone;
        let lot = |x: f32, y: f32, hx: f32, hy: f32| Lot {
            c: o + Vec2::new(x, y),
            half: Vec2::new(hx, hy),
            yaw: 0.0,
        };
        let slate = [0.50, 0.62, 0.98];
        let t = g + 5.0;
        // Terrace and the broad steps in front of it.
        self.block(
            lot(0.0, 0.0, 128.0, 62.0),
            g - 6.0,
            t,
            Shape::Box,
            limestone,
            [0.84, 0.82, 0.78],
            5,
        );
        for i in 0..10 {
            let up = t - (i + 1) as f32 * 0.5;
            self.block(
                lot(0.0, -62.0, 34.0, 1.6 * (i + 1) as f32),
                g - 3.0,
                up,
                Shape::Box,
                limestone,
                PALE,
                8,
            );
        }
        let wings = [
            // x, y, half sizes, storeys
            (0.0, 4.0, 40.0, 24.0, 7),
            (-68.0, -8.0, 30.0, 15.0, 5),
            (68.0, -8.0, 30.0, 15.0, 5),
            (-108.0, 6.0, 13.0, 46.0, 5),
            (108.0, 6.0, 13.0, 46.0, 5),
            (-62.0, 42.0, 34.0, 11.0, 4),
            (62.0, 42.0, 34.0, 11.0, 4),
            (0.0, 46.0, 24.0, 12.0, 5),
        ];
        for (x, y, hx, hy, storeys) in wings {
            let eaves = t + storeys as f32 * STOREY_M;
            let body = lot(x, y, hx, hy);
            self.block(body, t, eaves, Shape::Box, Material::Facade, [1.12; 3], 4);
            self.block(
                lot(x, y, hx + 0.8, hy + 0.8),
                eaves,
                eaves + 1.0,
                Shape::Box,
                limestone,
                PALE,
                6,
            );
            let (half, yaw) = if hy > hx {
                (Vec2::new(hy, hx), FRAC_PI_2)
            } else {
                (Vec2::new(hx, hy), 0.0)
            };
            let roof = Lot { half, yaw, ..body };
            self.block(
                roof,
                eaves + 0.9,
                eaves + 0.9 + half.y * 0.62,
                Shape::HipRoof,
                Material::StormRoof,
                slate,
                4,
            );
        }
        // Portico with its gable, and the galleries along the front.
        let hall = t + 7.0 * STOREY_M;
        let porch = |x: f32| o + Vec2::new(x, -31.0);
        self.colonnade(porch(-26.0), porch(26.0), t, hall - 6.0, 1.5, PALE);
        self.block(
            lot(0.0, -26.0, 29.0, 7.0),
            hall - 3.0,
            hall - 1.6,
            Shape::Box,
            limestone,
            PALE,
            6,
        );
        let gable = Lot {
            half: Vec2::new(7.5, 29.5),
            yaw: FRAC_PI_2,
            ..lot(0.0, -26.0, 0.0, 0.0)
        };
        self.block(
            gable,
            hall - 1.6,
            hall + 7.0,
            Shape::GableRoof,
            limestone,
            PALE,
            5,
        );
        for s in [-1.0f32, 1.0] {
            let row = |x: f32| o + Vec2::new(x * s, -29.0);
            self.colonnade(row(43.0), row(93.0), t, t + 9.0, 0.8, PALE);
            self.block(
                lot(68.0 * s, -26.5, 26.5, 3.8),
                t + 10.6,
                t + 11.2,
                Shape::Box,
                limestone,
                PALE,
                7,
            );
        }
        // The great dome over the hall, on a drum ringed with columns.
        let c = o + Vec2::new(0.0, 4.0);
        self.column(c, hall, hall + 16.0, (15.0, 15.0), limestone, PALE, 4);
        for i in 0..20 {
            let on = Vec2::from_angle(i as f32 / 20.0 * TAU) * 17.0;
            self.column(c + on, hall, hall + 15.0, (0.8, 0.7), limestone, PALE, 8);
        }
        self.column(
            c,
            hall + 15.0,
            hall + 17.0,
            (18.5, 18.5),
            limestone,
            PALE,
            5,
        );
        let dome = Lot {
            c,
            half: Vec2::splat(16.5),
            yaw: 0.0,
        };
        self.block(
            dome,
            hall + 16.5,
            hall + 38.0,
            Shape::Dome,
            Material::Bronze,
            [0.92, 0.80, 0.50],
            3,
        );
        self.column(
            c,
            hall + 36.0,
            hall + 48.0,
            (0.9, 0.05),
            Material::Bronze,
            [1.0, 0.9, 0.6],
            6,
        );
        for (x, y, r) in [
            (-108.0, -46.0, 12.0),
            (108.0, -46.0, 12.0),
            (-108.0, 50.0, 9.0),
            (108.0, 50.0, 9.0),
        ] {
            self.rotunda(o + Vec2::new(x, y), r, 17.0, 14, PALE);
        }
        for (x, y, up) in [
            (-41.0, -18.0, 38.0),
            (41.0, -18.0, 38.0),
            (-41.0, 27.0, 44.0),
            (41.0, 27.0, 44.0),
            (-94.0, 26.0, 32.0),
            (94.0, 26.0, 32.0),
            (-26.0, 58.0, 30.0),
            (26.0, 58.0, 30.0),
        ] {
            let p = o + Vec2::new(x, y);
            self.column(p, t, t + up, (3.4, 3.1), limestone, PALE, 5);
            self.column(p, t + up, t + up + 1.2, (4.0, 4.0), limestone, PALE, 7);
            self.column(
                p,
                t + up + 1.2,
                t + up + 12.0,
                (3.7, 0.05),
                Material::StormRoof,
                slate,
                5,
            );
        }
        // The Sunwalk: an open walkway from the eastern gallery to the monastery.
        let (a, b) = (o + Vec2::new(121.0, -4.0), DAIS - Vec2::new(48.0, 0.0));
        let deck = self.z(DAIS) + DAIS_HEIGHT_M;
        let mid = (a + b) * 0.5;
        let half = a.distance(b) * 0.5 + 3.0;
        let d = b - a;
        let (along, yaw) = (d.normalize(), d.y.atan2(d.x));
        let walk = |hy: f32| Lot {
            c: mid,
            half: Vec2::new(half, hy),
            yaw,
        };
        self.block(walk(4.0), deck - 1.6, deck, Shape::Box, limestone, PALE, 5);
        self.block(
            walk(4.6),
            deck + 5.6,
            deck + 8.2,
            Shape::GableRoof,
            Material::StormRoof,
            slate,
            5,
        );
        for s in [-3.4, 3.4] {
            let side = along.perp() * s;
            self.colonnade(a + side, b + side, deck, deck + 5.0, 0.4, PALE);
        }
        for i in 1..5 {
            let p = a.lerp(b, i as f32 / 5.0);
            let foot = self.z(p) - 2.0;
            self.column(p, foot, deck - 1.5, (1.9, 1.6), limestone, PALE, 6);
        }
    }

    /// The raised plaza that carries the Oathgate, with the monastery along its edge.
    fn monastery(&mut self) {
        let (p, g) = (DAIS, self.z(DAIS));
        let top = g + DAIS_HEIGHT_M;
        let stone = Material::PaleLimestone;
        self.column(p, g - 6.0, top, (53.0, 50.0), stone, [0.86, 0.84, 0.79], 4);
        // Narrow steps up the outside, on the side away from the palace.
        for i in 0..14 {
            let tread = Lot {
                c: p + Vec2::new(0.0, -52.0 - i as f32 * 1.1),
                half: Vec2::new(4.0, 1.1),
                yaw: 0.0,
            };
            self.block(
                tread,
                g - 2.0,
                top - 0.9 * (i as f32 + 0.5),
                Shape::Box,
                stone,
                PALE,
                8,
            );
        }
        let gate = Lot {
            c: p,
            half: Vec2::splat(30.0),
            yaw: 0.0,
        };
        self.block(
            gate,
            top - 0.5,
            top + 2.6,
            Shape::OathgateRing,
            Material::Bronze,
            [0.98, 0.84, 0.60],
            4,
        );
        self.column(p, top + 1.0, top + 7.5, (5.0, 4.8), stone, PALE, 6);
        let dome = Lot {
            half: Vec2::splat(5.2),
            ..gate
        };
        self.block(
            dome,
            top + 7.4,
            top + 13.0,
            Shape::Dome,
            Material::Bronze,
            [0.90, 0.78, 0.50],
            6,
        );
        for i in 0..11 {
            // Open towards the Sunwalk in the west and the steps in the south.
            let angle = -0.30 * TAU * 0.5 + i as f32 / 10.0 * TAU * 0.62;
            let on = Vec2::from_angle(angle);
            let mut dice = Dice::at(self.world, on * 100.0, 0x4B07);
            let cell = Lot {
                c: p + on * 40.5,
                half: Vec2::new(dice.range(3.6, 5.6), 3.8),
                yaw: angle + FRAC_PI_2,
            };
            let eaves = top + STOREY_M * dice.pick(&[1.0, 2.0, 2.0]);
            self.block(
                cell,
                top,
                eaves,
                Shape::Box,
                Material::Facade,
                [0.98, 0.94, 0.86],
                7,
            );
            let roof = Lot {
                half: cell.half + 0.4,
                ..cell
            };
            self.block(
                roof,
                eaves,
                eaves + 3.0,
                Shape::HipRoof,
                Material::StormRoof,
                [0.80, 0.80, 0.82],
                7,
            );
        }
    }

    /// Duelling arena, theatre, monument and the stalls of the market.
    fn squares(&mut self) {
        let stone = Material::PaleLimestone;
        let g = self.z(ARENA);
        self.column(
            ARENA,
            g - 1.0,
            g + 0.25,
            (18.5, 18.5),
            stone,
            [0.80, 0.66, 0.46],
            7,
        );
        for (row, r) in [20.0f32, 24.0, 28.0, 32.0].into_iter().enumerate() {
            const SIDES: usize = 28;
            for i in 0..SIDES {
                let angle = i as f32 / SIDES as f32 * TAU;
                // Two entrances to the sands.
                if row < 3 && i % (SIDES / 2) == 0 {
                    continue;
                }
                let seat = Lot {
                    c: ARENA + Vec2::from_angle(angle) * r,
                    half: Vec2::new(r * TAU * 0.5 / SIDES as f32 + 0.25, 2.05),
                    yaw: angle + FRAC_PI_2,
                };
                let top = g + 2.4 + row as f32 * 2.3 + if row == 3 { 3.0 } else { 0.0 };
                self.block(
                    seat,
                    g - 3.0,
                    top,
                    Shape::Box,
                    if row == 3 { Material::CremStone } else { stone },
                    [0.86, 0.83, 0.78],
                    7,
                );
            }
        }
        let g = self.z(THEATRE);
        let stage = Lot {
            c: THEATRE + Vec2::new(0.0, 14.0),
            half: Vec2::new(11.0, 5.0),
            yaw: 0.0,
        };
        self.block(
            stage,
            g - 2.0,
            g + 1.6,
            Shape::Box,
            Material::Timber,
            [0.95, 0.85, 0.7],
            8,
        );
        let scene = Lot {
            c: stage.c + Vec2::new(0.0, 5.0),
            half: Vec2::new(12.0, 1.4),
            yaw: 0.0,
        };
        self.block(
            scene,
            g - 2.0,
            g + 9.9,
            Shape::Box,
            Material::Facade,
            PALE,
            7,
        );
        for row in 0..5 {
            for i in 0..11 {
                let angle = -(i as f32 / 10.0) * TAU * 0.5;
                let r = 11.0 + row as f32 * 2.2;
                let bench = Lot {
                    c: THEATRE + Vec2::new(0.0, 6.0) + Vec2::from_angle(angle) * r,
                    half: Vec2::new(r * 0.158, 1.12),
                    yaw: angle + FRAC_PI_2,
                };
                let top = g + 0.6 + row as f32 * 0.8;
                self.block(bench, g - 2.0, top, Shape::Box, stone, PALE, 8);
            }
        }
        let g = self.z(MONUMENT);
        for (r, up) in [(7.0, 0.8), (5.4, 1.6), (3.0, 5.0)] {
            self.column(MONUMENT, g - 4.0, g + up, (r, r), stone, PALE, 7);
        }
        self.column(
            MONUMENT,
            g + 5.0,
            g + 24.0,
            (1.7, 0.5),
            Material::DarkAshlar,
            [1.0; 3],
            6,
        );
        for i in 0..64 {
            let p = MARKET + Vec2::new((i / 2) as f32 * 5.4, (i % 2) as f32 * 6.5);
            let mut dice = Dice::at(self.world, p, 0x4B08);
            if dice.unit() < 0.15 {
                continue;
            }
            let (z, dyes) = (
                self.z(p),
                [
                    KHOLIN_BLUE,
                    [0.72, 0.16, 0.12],
                    [0.86, 0.62, 0.18],
                    [0.24, 0.46, 0.26],
                    [0.90, 0.86, 0.78],
                    [0.50, 0.22, 0.48],
                ],
            );
            let stall = |hx: f32, hy: f32| Lot {
                c: p,
                half: Vec2::new(hx, hy),
                yaw: 0.0,
            };
            self.block(
                stall(1.7, 0.7),
                z - 0.5,
                z + 1.0,
                Shape::Box,
                Material::Timber,
                [0.9; 3],
                10,
            );
            for (x, y) in [(-1.9, -1.4), (1.9, -1.4), (-1.9, 1.4), (1.9, 1.4)] {
                self.column(
                    p + Vec2::new(x, y),
                    z - 0.5,
                    z + 2.6,
                    (0.07, 0.07),
                    Material::Timber,
                    [0.7; 3],
                    12,
                );
            }
            self.block(
                stall(2.2, 1.8),
                z + 2.5,
                z + 3.5,
                Shape::GableRoof,
                Material::Canvas,
                dice.pick(&dyes),
                9,
            );
        }
    }

    /// Dry, gentle ground outside the wall and off the roads.
    fn plot(&self, lot: &Lot, roads: &[(Vec2, Vec2, f32)], others: &[Lot]) -> bool {
        let clear = roads
            .iter()
            .all(|&(a, b, w)| segment_distance(lot.c, a, b) > w * 0.5 + lot.half.length() * 0.8);
        if !clear
            || others.iter().any(|o| o.overlaps(lot))
            || polygon_distance(&self.city.plan.wall, lot.c) < GLACIS_M + lot.half.length()
        {
            return false;
        }
        let wet = lot.corners().iter().any(|&p| {
            let g = geo_sample(self.world, self.city.plan.center + p.as_dvec2());
            g.is_water || g.ground.is_water() || g.wetness > 0.80 || g.chasm > 0.1
        });
        let (lo, hi) = self.span(lot);
        !wet && hi - lo < 0.2 * lot.half.length()
    }

    fn outskirts(&mut self) {
        let city = self.city;
        let reach = city.radius_m + OUTSKIRTS_M;
        let roads: Vec<(Vec2, Vec2, f32)> = (self.world.roads.iter())
            .flat_map(|r| r.points.windows(2).map(move |s| (s[0], s[1], r.width_m)))
            .map(|(a, b, w)| {
                let rel = |p: DVec2| (p - city.plan.center).as_vec2();
                (rel(a), rel(b), w)
            })
            .filter(|&(a, b, _)| segment_distance(Vec2::ZERO, a, b) < reach)
            .collect();
        let mut lots: Vec<Lot> = Vec::new();
        // Inns, stables and workshops along the roads to the gates.
        for &(a, b, width) in &roads {
            let len = a.distance(b);
            let x = (b - a) / len.max(0.01);
            for i in 0..(len / 12.0) as usize {
                for side in [-1.0f32, 1.0] {
                    let q = a + x * (i as f32 * 12.0 + 6.0);
                    let out = polygon_distance(&city.plan.wall, q);
                    let mut dice = Dice::at(self.world, q + x.perp() * side, 0x4B09);
                    if !(GLACIS_M..1_100.0).contains(&out)
                        || dice.unit() > 0.85 * (1.0 - out / 1_100.0).powf(1.3)
                    {
                        continue;
                    }
                    let half = Vec2::new(dice.range(3.6, 5.8), dice.range(3.4, 5.2));
                    let back = width * 0.5 + half.y + dice.range(3.0, 7.0);
                    let lot = Lot {
                        c: q + x.perp() * side * back,
                        half,
                        yaw: x.y.atan2(x.x) + if side < 0.0 { TAU * 0.5 } else { 0.0 },
                    };
                    if self.plot(&lot, &roads, &lots) {
                        lots.push(lot);
                        let storeys = 1 + (dice.unit() < 0.45) as u32;
                        self.house(lot, storeys, &mut dice);
                    }
                }
            }
        }
        // Farmsteads among the lavis fields: a house, a barn, and a wall against the storms.
        for i in 0..420 {
            let mut dice = Dice(hash2(self.world.seed ^ 0x4B0A, i, 7));
            let r = city.radius_m * 0.6 + (reach - city.radius_m * 0.6) * dice.unit().sqrt();
            let p = Vec2::from_angle(dice.unit() * TAU) * r;
            let yaw = dice.range(-0.4, 0.4);
            let farm = Lot {
                c: p,
                half: Vec2::splat(17.0),
                yaw,
            };
            if polygon_distance(&city.plan.wall, p) < 150.0 || !self.plot(&farm, &roads, &lots) {
                continue;
            }
            lots.push(farm);
            let (x, y) = (Vec2::from_angle(yaw), Vec2::from_angle(yaw).perp());
            let house = Lot {
                c: p - x * 5.0 + y * 7.0,
                half: Vec2::new(5.5, 4.0),
                yaw,
            };
            self.house(house, 1 + (dice.unit() < 0.3) as u32, &mut dice);
            let barn = Lot {
                c: p - x * 3.0 - y * 8.0,
                half: Vec2::new(8.0, 4.2),
                yaw,
            };
            let (lo, hi) = self.span(&barn);
            self.block(
                barn,
                lo - 0.8,
                hi + 3.4,
                Shape::Box,
                Material::FieldStone,
                [0.86, 0.80, 0.72],
                8,
            );
            let roof = Lot {
                half: barn.half + 0.5,
                ..barn
            };
            self.block(
                roof,
                hi + 3.4,
                hi + 6.6,
                Shape::GableRoof,
                Material::StormRoof,
                [0.78, 0.72, 0.66],
                8,
            );
            // Highstorms come from the east.
            let screen = [
                p + x * 14.0 - y * 15.0,
                p + x * 14.0 + y * 15.0,
                p - x * 9.0 + y * 15.0,
            ];
            for s in screen.windows(2) {
                let n = 4;
                for k in 0..n {
                    let at = |k: usize| {
                        let q = s[0].lerp(s[1], k as f32 / n as f32);
                        q.extend(self.z(q) + 2.2)
                    };
                    self.sloped(
                        at(k),
                        at(k + 1),
                        0.5,
                        3.6,
                        Shape::Box,
                        Material::FieldStone,
                        [0.82, 0.78, 0.72],
                        10,
                    );
                }
            }
        }
        for lot in lots {
            let r = lot.half.length() + 2.0;
            let n = (r / YARD_CELL_M).ceil() as i32;
            for i in -n..=n {
                for j in -n..=n {
                    let q = lot.c + Vec2::new(i as f32, j as f32) * YARD_CELL_M;
                    if q.distance(lot.c) < r + YARD_CELL_M * 0.5 {
                        self.out.yards.insert(yard_cell(q));
                    }
                }
            }
        }
    }
}

// Landmarks of Kholinar, metres from its centre. Their ground is levelled in
// `world/spots/kholinar.toml`.
const PALACE: Vec2 = Vec2::new(-14.0, 520.0);
const DAIS: Vec2 = Vec2::new(228.0, 476.0);
const DAIS_HEIGHT_M: f32 = 13.0;
const ARENA: Vec2 = Vec2::new(14.0, -241.0);
const THEATRE: Vec2 = Vec2::new(554.0, -454.0);
const MONUMENT: Vec2 = Vec2::new(-724.0, -433.0);
const MARKET: Vec2 = Vec2::new(-68.0, -12.0);

/// A convex-ish anticlockwise outline moved outwards by `by`.
fn grown(area: &[Vec2], by: f32) -> Vec<Vec2> {
    let n = area.len();
    (0..n)
        .map(|i| {
            let (a, b, c) = (area[(i + n - 1) % n], area[i], area[(i + 1) % n]);
            let out = |d: Vec2| -d.normalize_or(Vec2::X).perp();
            let (u, v) = (out(b - a), out(c - b));
            let miter = (u + v) / (1.0 + u.dot(v)).max(0.4);
            b + miter * by
        })
        .collect()
}

fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + d * t)
}

/// Smooth line through `pts` in steps of about `step`.
fn curve(pts: &[Vec2], step: f32) -> Vec<Vec2> {
    let mut out = vec![pts[0]];
    for i in 0..pts.len() - 1 {
        let (b, c) = (pts[i], pts[i + 1]);
        let a = if i > 0 { pts[i - 1] } else { b * 2.0 - c };
        let d = *pts.get(i + 2).unwrap_or(&(c * 2.0 - b));
        let n = (b.distance(c) / step).ceil().max(1.0) as usize;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            out.push(catmull_rom([a, b, c, d], t));
        }
    }
    out
}

fn catmull_rom([a, b, c, d]: [Vec2; 4], t: f32) -> Vec2 {
    0.5 * (2.0 * b
        + (c - a) * t
        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
        + (3.0 * b - a - 3.0 * c + d) * t * t * t)
}

/// A closed line measured by its length.
struct Ring<'a> {
    pts: &'a [Vec2],
    along: Vec<f32>,
}

impl<'a> Ring<'a> {
    fn new(pts: &'a [Vec2]) -> Self {
        let mut along = vec![0.0];
        for (i, p) in pts.iter().enumerate() {
            along.push(along[i] + p.distance(pts[(i + 1) % pts.len()]));
        }
        Self { pts, along }
    }
    fn length(&self) -> f32 {
        self.along[self.pts.len()]
    }
    fn at(&self, s: f32) -> Vec2 {
        let s = s.rem_euclid(self.length());
        let i = self
            .along
            .partition_point(|&a| a <= s)
            .clamp(1, self.pts.len())
            - 1;
        let t = (s - self.along[i]) / (self.along[i + 1] - self.along[i]).max(1e-3);
        self.pts[i].lerp(self.pts[(i + 1) % self.pts.len()], t)
    }
    fn nearest(&self, p: Vec2) -> f32 {
        (0..self.pts.len())
            .map(|i| {
                let (a, b) = (self.pts[i], self.pts[(i + 1) % self.pts.len()]);
                let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                (p.distance(a.lerp(b, t)), self.along[i] + a.distance(b) * t)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap()
            .1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use roshar_pack::Windblade;

    fn town() -> WorldPack {
        let mut world = crate::tests::synthetic_world();
        let site = world.settlements[0].clone();
        let square = |c: Vec2, r: f32| {
            [(-r, -r), (r, -r), (r, r), (-r, r)]
                .map(|(x, y)| c + Vec2::new(x, y))
                .to_vec()
        };
        world.cities = vec![CityPlan {
            settlement: site.name,
            center: site.pos,
            wall: square(Vec2::ZERO, 900.0).into_iter().rev().collect(),
            gates: vec![Vec2::new(0.0, -900.0), Vec2::new(900.0, 0.0)],
            parks: vec![square(Vec2::new(-300.0, 0.0), 40.0)],
            temples: vec![Vec3::new(300.0, 0.0, 14.0)],
            blocks: vec![square(Vec2::new(0.0, -80.0), 30.0)],
            windblades: vec![Windblade {
                crest: vec![Vec2::new(-200.0, 200.0), Vec2::new(0.0, 240.0)],
                half_m: 14.0,
                height_m: 30.0,
            }],
        }];
        world
    }

    #[test]
    fn blocks_are_lined_with_houses_that_do_not_overlap() {
        let world = town();
        let city = City::new(&world.cities[0]);
        let built = city.built(&world);
        let houses: Vec<Lot> = (built.solids.iter())
            .filter(|s| s.material == Material::Facade && s.pos.truncate().length() < 130.0)
            .map(|s| Lot {
                c: s.pos.truncate(),
                half: s.half.truncate(),
                yaw: s.rot.to_scaled_axis().z,
            })
            .collect();
        assert!(houses.len() > 20, "{} houses", houses.len());
        for (i, a) in houses.iter().enumerate() {
            assert!(houses[i + 1..].iter().all(|b| !a.overlaps(b)));
        }
    }

    #[test]
    fn the_wall_is_closed_except_for_its_gates() {
        let world = town();
        let city = City::new(&world.cities[0]);
        let ring = Ring::new(&city.plan.wall);
        let walls: Vec<&Solid> = (city.built(&world).solids.iter())
            .filter(|s| s.shape == Shape::Box && s.half.y == WALL_HALF_M)
            .collect();
        for k in 0..(ring.length() / 7.0) as usize {
            let p = ring.at(k as f32 * 7.0);
            if city.plan.gates.iter().any(|g| g.distance(p) < 9.0) {
                continue;
            }
            let covered = walls.iter().any(|s| {
                let q = s.rot.inverse() * (p - s.pos.truncate()).extend(0.0);
                q.x.abs() < s.half.x + 3.0 && q.y.abs() < s.half.y + 3.0
            });
            assert!(covered, "gap in the wall at {p}");
        }
    }

    #[test]
    fn streets_blocks_and_fields_are_told_apart() {
        let world = town();
        let city = City::new(&world.cities[0]);
        let at = |x: f64, y: f64| city.within(city.plan.center + DVec2::new(x, y));
        assert_eq!(at(0.0, 0.0), CityGround::Street);
        assert_eq!(at(0.0, -80.0), CityGround::Yard);
        assert_eq!(at(-300.0, 0.0), CityGround::Park);
        assert_eq!(at(0.0, 912.0), CityGround::Glacis);
        assert_eq!(at(0.0, 2_000.0), CityGround::Outside);
        assert_eq!(at(-2_000.0, 0.0), CityGround::Outside);
    }
}
