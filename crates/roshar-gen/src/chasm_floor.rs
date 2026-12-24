//! The floors of the chasms in the Shattered Plains: pools that the storms leave, what the floods carry along and
//! jam between the walls, what has fallen from the plateaus, and what grows on the walls.

use std::cell::RefCell;

use glam::{DVec2, DVec3, Mat3, Quat, Vec3};
use roshar_pack::{Material, Shape, Solid, WorldPack};

use crate::base_terrain::TerrainBase;
use crate::geology::{EmitArea, GeoSample, NARAK_CENTER};
use crate::land::land;
use crate::noise::{grad_noise2, hash2, smoothstep, splitmix64, u64_to_f32};

/// Cell of the lattice of pools, and the largest radius of one.
const POOL_CELL_M: f64 = 32.0;
const POOL_M: f32 = 7.5;

#[derive(Clone, Copy)]
struct Pool {
    at: DVec2,
    r: f32,
    /// Height of the water.
    level: f32,
}

type PoolSlot = (u64, i64, i64, Option<Pool>);

thread_local! {
    static POOLS: RefCell<Vec<PoolSlot>> = RefCell::new(vec![(0, i64::MAX, 0, None); 512]);
}

pub(crate) fn unit(state: &mut u64) -> f32 {
    *state = splitmix64(*state);
    u64_to_f32(*state)
}

/// A pool stands in some cells of the lattice, where there is room for it on the floor.
fn pool_of(base: &TerrainBase, x: i64, y: i64) -> Option<Pool> {
    let key = base.chasms.key();
    let slot = (x.wrapping_mul(31) ^ y.wrapping_mul(977)) as usize % 512;
    POOLS.with_borrow_mut(|memo| {
        if (memo[slot].0, memo[slot].1, memo[slot].2) != (key, x, y) {
            memo[slot] = (key, x, y, make_pool(base, x, y));
        }
        memo[slot].3
    })
}

fn make_pool(base: &TerrainBase, x: i64, y: i64) -> Option<Pool> {
    let mut roll = hash2(0x9001_C4A5, x, y);
    let share = unit(&mut roll);
    let at = DVec2::new(
        x as f64 + 0.5 + 0.7 * (unit(&mut roll) as f64 - 0.5),
        y as f64 + 0.5 + 0.7 * (unit(&mut roll) as f64 - 0.5),
    ) * POOL_CELL_M;
    if share > 0.42 || base.chasms.sample(at, 1.0).floor < 0.985 {
        return None;
    }
    let level = base.sample(at, 1.0).height - 0.12;
    let mut r = 2.2 + (POOL_M - 2.2) * unit(&mut roll).powf(1.4);
    while r > 1.8 {
        let level_ground = (0..8).all(|k| {
            let p = at + DVec2::from_angle(k as f64 * 0.785) * (r as f64 + 2.5);
            (base.sample(p, 1.0).height - level).abs() < 0.55
        });
        if level_ground {
            return Some(Pool { at, r, level });
        }
        r *= 0.7;
    }
    None
}

/// Distance to the edge of the nearest pool, positive in the water, and the height of its water.
pub(crate) fn pool(base: &TerrainBase, p: DVec2) -> Option<(f32, f32)> {
    let c = (p / POOL_CELL_M).floor().as_i64vec2();
    let mut best: Option<(f32, f32)> = None;
    for y in c.y - 1..=c.y + 1 {
        for x in c.x - 1..=c.x + 1 {
            let Some(pool) = pool_of(base, x, y) else {
                continue;
            };
            let d = p.distance(pool.at) as f32;
            if d > pool.r + 6.0 {
                continue;
            }
            let ragged = grad_noise2(0x9001, p / 3.7) * 0.32 * pool.r.min(4.0);
            let inside = pool.r - d + ragged - 0.4;
            if best.is_none_or(|b| inside > b.0) {
                best = Some((inside, pool.level));
            }
        }
    }
    best
}

/// Share of the depth of a chasm from which its floor is flat enough to stand on.
pub(crate) const FLOOR: f32 = 0.93;

/// How likely a plant is on the floor of a chasm, `0..1`. They crowd at the foot of the walls, around pools and in
/// patches where something has caught, and leave bare the way that the floods take.
pub(crate) fn growth(geo: &GeoSample, xy: DVec2) -> f32 {
    // Nothing with a trunk stands on the walls.
    if geo.chasm < FLOOR {
        return 0.0;
    }
    let patch = 0.65 * grad_noise2(0x6701, xy / 19.0) + 0.35 * grad_noise2(0x6702, xy / 7.0);
    let foot = 1.0 - smoothstep(0.96, 0.998, geo.chasm);
    let bank = smoothstep(0.60, 0.66, geo.wetness);
    (smoothstep(0.02, 0.30, patch) + 0.55 * foot + 0.5 * bank).clamp(0.05, 1.0)
}

const WOOD: [f32; 3] = [0.44, 0.47, 0.50];
const BONE: [f32; 3] = [1.02, 0.96, 0.84];
const STEEL: [f32; 3] = [0.60, 0.70, 0.95];

/// Add a solid if it stands in `node`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn put(
    node: EmitArea,
    out: &mut Vec<Solid>,
    at: DVec3,
    rot: Quat,
    half: Vec3,
    (shape, material): (Shape, Material),
    tint: [f32; 3],
    min_lod: u8,
) {
    let p = at.truncate() - node.origin;
    if p.min_element() >= 0.0 && p.max_element() < node.size && min_lod <= node.lod {
        out.push(Solid {
            pos: p.as_vec2().extend(at.z as f32),
            rot,
            half,
            shape,
            material,
            tint,
            min_lod,
        });
    }
}

pub(crate) struct Vine {
    pub at: DVec3,
    pub rot: Quat,
    pub half: Vec3,
    pub tint: [f32; 3],
    pub long: f32,
}

/// Vines down the wall at `p`, up to 5 m and `longer` long. `level` is the shape of the wall, cheaper than the
/// `height` of the finished ground.
pub(crate) fn vine(
    p: DVec2,
    level: &impl Fn(DVec2) -> f32,
    height: &mut impl FnMut(DVec2) -> f32,
    longer: f32,
    roll: &mut u64,
) -> Option<Vine> {
    let rise = |d: DVec2| (level(p + d) - level(p - d)) as f64;
    let up = DVec2::new(rise(DVec2::X * 0.5), rise(DVec2::Y * 0.5));
    // Only on what is steep enough to hang from.
    if up.length() < 1.7 {
        return None;
    }
    let up = up.normalize();
    let along = -up.perp();
    // From where the wall is `long / 2` higher than here down to where it is as much lower.
    let long = 5.0 + longer * unit(roll).powi(2);
    let z = level(p);
    let mut end = |way: f64| {
        let (mut q, mut h) = (p, z);
        for k in 1..40 {
            let next = p + up * way * k as f64 * 0.3;
            let there = level(next);
            // The wall ends where it is no longer steep.
            if (there - h) as f64 * way <= 0.45 {
                break;
            }
            (q, h) = (next, there);
            if (h - z).abs() >= long * 0.5 {
                break;
            }
        }
        q.extend(height(q) as f64)
    };
    let (top, foot) = (end(1.0), end(-1.0));
    let d = (top - foot).as_vec3();
    if d.length() < 3.0 {
        return None;
    }
    let hang = d.normalize();
    let side = along.as_vec2().extend(0.0);
    let wall = hang.cross(side).normalize();
    let shade = 0.75 + 0.5 * unit(roll);
    let green = match unit(roll) {
        t if t < 0.7 => [0.27, 0.46, 0.15],
        t if t < 0.9 => [0.46, 0.48, 0.16],
        _ => [0.52, 0.22, 0.14],
    };
    Some(Vine {
        at: (top + foot) * 0.5 - (wall * 0.22).as_dvec3(),
        rot: Quat::from_mat3(&Mat3::from_cols(side, wall, hang)).normalize(),
        half: Vec3::new(1.1 + 1.9 * unit(roll), 0.16, d.length() * 0.5),
        tint: green.map(|c| c * shade),
        long,
    })
}

struct Floor<'a, F> {
    base: &'a TerrainBase,
    node: EmitArea,
    height: &'a mut F,
    out: &'a mut Vec<Solid>,
}

/// What lies and hangs in the chasms of `node`.
pub(crate) fn emit<F: FnMut(DVec2) -> f32>(
    world: &WorldPack,
    node: EmitArea,
    height: &mut F,
    out: &mut Vec<Solid>,
) {
    if node.lod < 12 {
        return;
    }
    let Some(base) = land(world).base() else {
        return;
    };
    // The plains end over kilometres, so the middle of a cell tells whether it lies outside them.
    let middle = node.origin + DVec2::splat(node.size * 0.5);
    if node.size < 600.0 && base.chasms.inside(middle) <= 0.02 {
        return;
    }
    let mut floor = Floor {
        base,
        node,
        height,
        out,
    };
    floor.each(4.2, 6.0, 0x5EED_0001, Floor::wall_growth);
    floor.each(8.5, 6.0, 0x5EED_0002, Floor::remains);
    floor.each(26.0, 26.0, 0x5EED_0003, Floor::wedged);
}

impl<F: FnMut(DVec2) -> f32> Floor<'_, F> {
    /// Call `place` once for every cell of a lattice that may reach into the area.
    fn each(&mut self, cell: f64, reach: f64, seed: u64, place: fn(&mut Self, DVec2, u64)) {
        let from = ((self.node.origin - reach) / cell).floor().as_i64vec2();
        let to = ((self.node.origin + self.node.size + reach) / cell)
            .floor()
            .as_i64vec2();
        for y in from.y..=to.y {
            for x in from.x..=to.x {
                let mut roll = hash2(seed, x, y);
                let jitter = DVec2::new(unit(&mut roll) as f64, unit(&mut roll) as f64);
                let p = (DVec2::new(x as f64, y as f64) + jitter) * cell;
                // Narak has chasms of its own.
                if p.distance(NARAK_CENTER) > 1_000.0 {
                    place(self, p, roll);
                }
            }
        }
    }

    /// Depth of the chasm: the shape of its walls without the small relief, and much cheaper than the height.
    fn depth(&self, p: DVec2) -> f32 {
        self.base.chasms.sample(p, 1.0).depth_m
    }

    fn floor(&self, p: DVec2) -> f32 {
        self.base.chasms.sample(p, 1.0).floor
    }

    #[allow(clippy::too_many_arguments)]
    fn put(
        &mut self,
        at: DVec3,
        rot: Quat,
        half: Vec3,
        shape: Shape,
        material: Material,
        tint: [f32; 3],
        min_lod: u8,
    ) {
        put(
            self.node,
            self.out,
            at,
            rot,
            half,
            (shape, material),
            tint,
            min_lod,
        );
    }

    /// Round pole from `a` to `b`, `r` thick at its ends.
    fn pole(&mut self, a: DVec3, b: DVec3, r: (f32, f32), of: Material, tint: [f32; 3], lod: u8) {
        let d = (b - a).as_vec3();
        let rot = Quat::from_rotation_arc(Vec3::Z, d.normalize_or(Vec3::Z));
        let half = Vec3::new(r.0, r.1, d.length() * 0.5);
        self.put((a + b) * 0.5, rot, half, Shape::Cylinder, of, tint, lod);
    }

    /// Vines down the walls, and fungus in shelves where it is damp.
    fn wall_growth(&mut self, p: DVec2, mut roll: u64) {
        let kind = unit(&mut roll);
        if kind > 0.72 || !(0.12..FLOOR).contains(&self.floor(p)) {
            return;
        }
        let rise = |d: DVec2| (self.depth(p - d) - self.depth(p + d)) as f64;
        let up = DVec2::new(rise(DVec2::X * 0.5), rise(DVec2::Y * 0.5));
        // Only on what is steep enough to hang from.
        if up.length() < 2.0 {
            return;
        }
        let up = up.normalize();
        let along = -up.perp();
        if kind > 0.5 {
            for k in 0..2 + (unit(&mut roll) * 4.0) as i32 {
                let q = p + along * (k as f64 * 0.8 - 1.0) + up * (unit(&mut roll) as f64 - 0.5);
                let size = 0.25 + 0.5 * unit(&mut roll);
                let tint = match unit(&mut roll) {
                    t if t < 0.6 => [0.50, 0.36, 0.27],
                    _ => [0.56, 0.53, 0.40],
                };
                let q = q.extend((self.height)(q) as f64);
                let half = Vec3::new(size, size * 0.8, size * 0.16);
                let rot = Quat::from_rotation_z(unit(&mut roll) * 6.3);
                self.put(q, rot, half, Shape::Dome, Material::Canvas, tint, 13);
            }
            return;
        }
        let base = self.base;
        let level = |p: DVec2| -base.chasms.sample(p, 1.0).depth_m;
        if let Some(v) = vine(p, &level, self.height, 17.0, &mut roll) {
            let low = if v.long > 14.0 { 12 } else { 13 };
            self.put(
                v.at,
                v.rot,
                v.half,
                Shape::Vines,
                Material::Canvas,
                v.tint,
                low,
            );
        }
    }

    /// What the floods leave on the floor, and what falls from the plateaus.
    fn remains(&mut self, p: DVec2, mut roll: u64) {
        let kind = unit(&mut roll);
        if kind > 0.175 || self.floor(p) < 0.97 {
            return;
        }
        let ground = (self.height)(p) as f64;
        let turn = unit(&mut roll) as f64 * std::f64::consts::TAU;
        let d = DVec2::from_angle(turn);
        let wet = pool(self.base, p).is_some_and(|w| w.0 > -0.3);
        if kind < 0.055 {
            // A trunk, with the stumps of its branches.
            let half = 1.6 + 2.8 * unit(&mut roll) as f64;
            let r = 0.12 + 0.24 * unit(&mut roll);
            let (a, b) = (p - d * half, p + d * half);
            if self.floor(a) < 0.95 || self.floor(b) < 0.95 {
                return;
            }
            // Floors at different heights meet in places.
            if ((self.height)(a) - (self.height)(b)).abs() > 1.5 {
                return;
            }
            let lift = r as f64 * 0.5;
            let a = a.extend((self.height)(a) as f64 + lift);
            let b = b.extend((self.height)(b) as f64 + lift + 0.7 * unit(&mut roll) as f64);
            self.pole(a, b, (r, r * 0.6), Material::Timber, WOOD, 12);
            for _ in 0..3 {
                let from = a.lerp(b, 0.35 + 0.6 * unit(&mut roll) as f64);
                let out = d.perp() * (unit(&mut roll) as f64 - 0.5) * 2.4;
                let to = from + (out + d * 0.5).extend(0.2 + 0.9 * unit(&mut roll) as f64);
                self.pole(from, to, (r * 0.35, r * 0.12), Material::Timber, WOOD, 13);
            }
        } else if kind < 0.10 {
            // A heap of branches.
            for _ in 0..7 + (unit(&mut roll) * 5.0) as i32 {
                let out = DVec2::from_angle(unit(&mut roll) as f64 * 6.3);
                let a = p + out * (0.6 + 1.2 * unit(&mut roll) as f64);
                let b = p - out * (0.2 + 1.1 * unit(&mut roll) as f64);
                let a = a.extend(ground - 0.05);
                let b = b.extend(ground + 0.15 + 0.8 * unit(&mut roll) as f64);
                let r = 0.03 + 0.06 * unit(&mut roll);
                let tint = WOOD.map(|c| c * (0.7 + 0.5 * r * 10.0));
                self.pole(a, b, (r, r * 0.5), Material::Timber, tint, 13);
            }
        } else if kind < 0.112 {
            self.bridge(p, ground, turn as f32, &mut roll);
        } else if kind < 0.150 {
            if !wet {
                self.bones(p, ground, turn as f32, &mut roll);
            }
        } else if kind < 0.158 {
            // A plate that a chasmfiend has shed.
            let size = 0.9 + 1.5 * unit(&mut roll);
            let rot = Quat::from_rotation_z(turn as f32)
                * Quat::from_rotation_x(0.25 + 0.5 * unit(&mut roll));
            let tint = [0.36, 0.25, 0.36].map(|c| c * (0.8 + 0.5 * unit(&mut roll)));
            self.put(
                p.extend(ground - 0.15 * size as f64),
                rot,
                Vec3::new(size * 1.5, size, size * 0.55),
                Shape::Cupola,
                Material::FieldStone,
                tint,
                12,
            );
        }
    }

    /// Pieces of a bridge that went over the edge.
    fn bridge(&mut self, p: DVec2, ground: f64, yaw: f32, roll: &mut u64) {
        let timber = [0.58, 0.58, 0.56];
        for k in 0..2 {
            let turn = yaw + (unit(roll) - 0.5) * 1.4;
            let half = Vec3::new(1.4 + 1.8 * unit(roll), 1.1, 0.07);
            let tilt = 0.12 + 0.35 * unit(roll);
            let q = p + DVec2::from_angle(yaw as f64) * (k as f64 * 3.4 - 1.7);
            let rot = Quat::from_rotation_z(turn) * Quat::from_rotation_y(-tilt);
            let z = ground + (tilt.sin() * half.x) as f64 + 0.05;
            self.put(
                q.extend(z),
                rot,
                half,
                Shape::Box,
                Material::Timber,
                timber,
                12,
            );
            // The beams under the planks.
            for y in [-0.85f32, 0.85] {
                let at = q.extend(z) + (rot * Vec3::new(0.0, y, -0.16)).as_dvec3();
                let beam = Vec3::new(half.x + 0.3, 0.09, 0.10);
                self.put(at, rot, beam, Shape::Box, Material::Timber, WOOD, 13);
            }
        }
        for _ in 0..5 {
            let q =
                p + DVec2::from_angle(unit(roll) as f64 * 6.3) * (1.5 + 2.5 * unit(roll) as f64);
            let rot = Quat::from_rotation_z(unit(roll) * 6.3) * Quat::from_rotation_y(0.1);
            let half = Vec3::new(0.6 + 0.6 * unit(roll), 0.12, 0.03);
            let z = (self.height)(q) as f64 + 0.08;
            self.put(
                q.extend(z),
                rot,
                half,
                Shape::Box,
                Material::Timber,
                timber,
                13,
            );
        }
    }

    /// A soldier or bridgeman whom the last storm but a few left here.
    fn bones(&mut self, p: DVec2, ground: f64, yaw: f32, roll: &mut u64) {
        let of = Material::PaleLimestone;
        let turn = Quat::from_rotation_z(yaw);
        let spot =
            |x: f32, y: f32, z: f32| p.extend(ground) + (turn * Vec3::new(x, y, z)).as_dvec3();
        self.pole(
            spot(-0.30, 0.0, 0.05),
            spot(0.32, 0.02, 0.05),
            (0.025, 0.022),
            of,
            BONE,
            13,
        );
        // Ribs stand up out of the crem.
        for k in 0..6 {
            let x = -0.02 + k as f32 * 0.06;
            let half = Vec3::new(0.16 - 0.008 * k as f32, 0.012, 0.15 - 0.01 * k as f32);
            let rot = turn * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
            self.put(spot(x, 0.0, 0.10), rot, half, Shape::Arch, of, BONE, 13);
        }
        let head = spot(0.52, 0.10 * (unit(roll) - 0.5), 0.09);
        self.put(
            head,
            turn,
            Vec3::new(0.13, 0.10, 0.11),
            Shape::Rock,
            of,
            BONE,
            13,
        );
        for (x, y, long) in [
            (-0.35f32, 0.10f32, 0.46f32),
            (-0.35, -0.10, 0.46),
            (0.3, 0.18, 0.32),
            (0.3, -0.18, 0.32),
        ] {
            let bend = (unit(roll) - 0.5) * 1.5
                + if x < 0.0 {
                    std::f32::consts::PI
                } else {
                    2.0 * y.signum()
                };
            let to = (x + long * bend.cos(), y + long * bend.sin());
            self.pole(
                spot(x, y, 0.04),
                spot(to.0, to.1, 0.04),
                (0.024, 0.020),
                of,
                BONE,
                13,
            );
            let on = bend + (unit(roll) - 0.5) * 1.6;
            let end = (to.0 + long * on.cos(), to.1 + long * on.sin());
            self.pole(
                spot(to.0, to.1, 0.04),
                spot(end.0, end.1, 0.03),
                (0.018, 0.015),
                of,
                BONE,
                13,
            );
        }
        if unit(roll) < 0.6 {
            // A spear beside it.
            let (a, b) = (spot(-1.1, 0.7, 0.05), spot(1.0, 0.55, 0.12));
            self.pole(
                a,
                b,
                (0.020, 0.020),
                Material::Timber,
                [0.80, 0.68, 0.52],
                13,
            );
            let tip = b + (b - a).normalize() * 0.16;
            self.pole(b, tip, (0.045, 0.004), Material::Bronze, STEEL, 13);
        }
        if unit(roll) < 0.45 {
            let at = spot(0.1, -0.85, 0.10);
            let lean = turn * Quat::from_rotation_x(0.3);
            let half = Vec3::new(0.38, 0.38, 0.03);
            self.put(
                at,
                lean,
                half,
                Shape::Cylinder,
                Material::Timber,
                [0.44, 0.50, 0.74],
                13,
            );
        }
        if unit(roll) < 0.3 {
            // Spheres that have kept some of their light.
            for k in 0..3 {
                let at = spot(-0.15 + 0.06 * k as f32, 0.24 + 0.05 * unit(roll), 0.03);
                let half = Vec3::splat(0.022);
                let tint = [[0.6, 0.9, 1.4], [1.3, 0.5, 0.5], [0.6, 1.3, 0.7]][k];
                self.put(
                    at,
                    turn,
                    half,
                    Shape::Dome,
                    Material::StormlightGlass,
                    tint,
                    13,
                );
            }
        }
    }

    /// Trunks that a flood has jammed between the walls, high over the floor.
    fn wedged(&mut self, p: DVec2, mut roll: u64) {
        if unit(&mut roll) > 0.7 || self.floor(p) < 0.97 {
            return;
        }
        let up = 6.0 + 13.0 * unit(&mut roll);
        let above = self.depth(p) - up;
        // Longer trunks do not grow anywhere near.
        const LONG: f64 = 25.0;
        let mut best: Option<(DVec2, f64, f64)> = None;
        for k in 0..8 {
            let d = DVec2::from_angle(k as f64 * std::f64::consts::PI / 8.0);
            let far = best.map_or(LONG, |(_, a, b)| a + b);
            let reach = |d: DVec2, far: f64| {
                let wall = |r: f64| self.depth(p + d * r) < above;
                let r = (1..=far as i32).map(f64::from).find(|&r| wall(r))?;
                Some(if wall(r - 0.5) { r - 0.5 } else { r })
            };
            if let Some(a) = reach(d, far)
                && let Some(b) = reach(-d, far - a)
                && a + b < far
            {
                best = Some((d, a, b));
            }
        }
        let Some((d, a, b)) = best else { return };
        let over = (self.height)(p) + up;
        for k in 0..2 + (unit(&mut roll) * 3.0) as i32 {
            let mut ends = [d * (a + 0.5), -d * (b + 0.5)].map(|to| {
                let aside = d.perp() * (unit(&mut roll) as f64 - 0.5) * 2.6;
                let z = over as f64 + (unit(&mut roll) as f64 - 0.5) * 3.0;
                (p + to + aside).extend(z)
            });
            if k > 0 {
                // The smaller ones hang on the first by one end.
                ends[1] = ends[0].lerp(ends[1], 0.35 + 0.5 * unit(&mut roll) as f64);
            }
            let r = if k == 0 { 0.30 } else { 0.10 } + 0.12 * unit(&mut roll);
            let low = if k == 0 { 12 } else { 13 };
            self.pole(ends[0], ends[1], (r, r * 0.6), Material::Timber, WOOD, low);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geology::geo_sample;
    use crate::objects::{CellId, generate_object_cell};
    use crate::tests::real_world;
    use rayon::prelude::*;

    /// A place to stand on the floor of a chasm near `near`, and the direction in which one can walk farthest.
    fn find_chasm_walk(world: &WorldPack, near: DVec2) -> Option<(DVec2, DVec2)> {
        let base = land(world).base()?;
        let open = |p: DVec2| base.chasms.sample(p, 1.0).floor > 0.96;
        let run = |p: DVec2, d: DVec2, far: usize| {
            (1..far)
                .take_while(|&k| open(p + d * 4.0 * k as f64))
                .count()
        };
        // Width of the floor across the way, in metres.
        let wide = |p: DVec2, d: DVec2| 4.0 * (run(p, d.perp(), 12) + run(p, -d.perp(), 12)) as f64;
        let mut best = (0.0, None);
        for k in 0..1_600 {
            // Sunflower seeds: evenly around `near`, the nearest first.
            let r = 45.0 * (k as f64).sqrt();
            let p = near + DVec2::from_angle(k as f64 * 2.399_963) * r;
            if !open(p) {
                continue;
            }
            for i in 0..24 {
                let d = DVec2::from_angle(i as f64 * std::f64::consts::TAU / 24.0);
                let far = run(p, d, 36);
                if far < 12 {
                    continue;
                }
                // Neither a crack nor a canyon, and nobody stands against a wall.
                let near_wall = run(p, d.perp(), 3).min(run(p, -d.perp(), 3)) < 1;
                let odd: f64 = [0.0, 24.0, 48.0, 72.0]
                    .map(|k| (wide(p + d * k, d) - 20.0).abs())
                    .iter()
                    .sum();
                let score =
                    100.0 + far as f64 - odd * 0.5 - r * 0.02 - 40.0 * near_wall as u8 as f64;
                if score > best.0 {
                    best = (score, Some((p, d)));
                }
            }
        }
        best.1
    }

    #[test]
    fn a_chasm_floor_has_pools_and_remains_that_lie_on_it() {
        let Some(world) = real_world() else { return };
        let base = land(world).base().unwrap();
        let (at, dir) = find_chasm_walk(world, DVec2::new(4_430_700.0, 949_800.0)).unwrap();
        let ground = |p: DVec2| geo_sample(world, p);
        for k in 0..12 {
            assert!(ground(at + dir * 4.0 * k as f64).chasm > 0.9);
        }

        // Pools: water is level, and the bank rises out of it.
        let mut pools = 0;
        let c = (at / POOL_CELL_M).floor().as_i64vec2();
        for (x, y) in (-12..=12).flat_map(|y| (-12..=12).map(move |x| (c.x + x, c.y + y))) {
            let Some(pool) = pool_of(base, x, y) else {
                continue;
            };
            pools += 1;
            let g = ground(pool.at);
            assert!(
                g.is_water && (g.height - pool.level).abs() < 0.01,
                "{:?}",
                pool.at
            );
            let bank = ground(pool.at + DVec2::X * (pool.r as f64 + 4.0));
            assert!((bank.height - pool.level).abs() < 1.6, "{:?}", pool.at);
        }

        let middle = CellId::at(0, at);
        let cells: Vec<_> = (0..25u32)
            .into_par_iter()
            .map(|k| {
                let (x, y) = (middle.x + k % 5 - 2, middle.y + k / 5 - 2);
                generate_object_cell(world, CellId { tier: 0, x, y })
            })
            .collect();
        let (mut vines, mut poles, mut planks, mut bones, mut jammed) = (0, 0, 0, 0, 0);
        for cell in &cells {
            for s in cell.solids.iter().map(|s| s.solid) {
                let p = cell.id.origin_m() + s.pos.truncate().as_dvec2();
                let g = ground(p);
                if g.chasm < 0.1 {
                    continue;
                }
                match (s.shape, s.material) {
                    (Shape::Vines, _) => {
                        // Against the wall, neither in it nor far off.
                        assert!((s.pos.z - g.height).abs() < s.half.z + 2.0, "{p}");
                        vines += 1;
                    }
                    (Shape::Cylinder, Material::Timber) => {
                        let foot = (s.rot * (Vec3::Z * s.half.z)).z.abs();
                        assert!(s.pos.z + foot > g.height - 0.6, "under ground at {p}");
                        poles += 1;
                        assert!(foot < 6.0, "a mast at {p}");
                        jammed += (s.pos.z - g.height > 5.0) as i32;
                    }
                    (Shape::Box, Material::Timber) => {
                        assert!(s.pos.z > g.height - 1.0, "{p}");
                        planks += 1;
                    }
                    (Shape::Arch, Material::PaleLimestone) => {
                        assert!((s.pos.z - g.height).abs() < 0.5, "{p}");
                        bones += 1;
                    }
                    _ => continue,
                }
                let what = (s.shape, s.min_lod, s.material);
                println!("{what:?} {:.1} {:.1} +{:.1}", p.x, p.y, s.pos.z - g.height);
            }
        }
        println!("{pools} pools, {vines} vines, {poles} poles, {planks} planks, {bones} ribs");
        assert!(jammed > 0, "no trunk between the walls");
        assert!(pools > 3 && vines > 100 && poles > 30 && planks > 3 && bones > 5);
    }
}
