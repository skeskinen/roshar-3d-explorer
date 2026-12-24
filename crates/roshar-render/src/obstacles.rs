//! What stands around someone on foot: the walls that stop them, and the stairs, bridges and roofs that carry them.
//!
//! These are the very triangles that are drawn, so that nobody walks through what they see or stands on what they
//! don't. Only those within some metres are taken, so everything here is quick enough to ask many times a frame.

use std::sync::{Arc, OnceLock};

use glam::{DVec2, DVec3, IVec2, Mat3, Vec2, Vec3};
use roshar_gen::{CellId, THERE, generate_object_cell};
use roshar_pack::{Material, Shape, WorldPack};

use crate::{
    meshes::build_solid_geometry,
    objects::{ObjectManager, ReadyCell},
};

/// Everything within this distance of the middle is known, along x and y.
pub const REACH_M: f64 = 32.0;
/// Side of the squares that the triangles are sorted into.
const SQUARE_M: f32 = 2.0;
const SIDE: i32 = (2.0 * REACH_M as f32 / SQUARE_M) as i32;
/// How far around cells are asked for things that reach over their borders.
const PAD_M: f64 = 90.0;

/// The body of someone on foot: three balls over each other. Below them is what a leg can step over.
const GIRTH_M: f32 = 0.27;
const BALLS_M: [f32; 3] = [0.76, 1.12, 1.48];
/// As high as a step can be.
pub const STEP_M: f64 = 0.46;
/// Steeper than about 50 degrees nobody stands.
const FLAT: f32 = 0.64;

#[derive(Clone, Copy, Debug)]
struct Triangle {
    corners: [Vec3; 3],
    normal: Vec3,
    material: Material,
}

/// The solids and trees around a place. Positions given and returned are in the world.
pub struct Obstacles {
    pub mid: DVec2,
    /// Whether these stand in Shadesmar.
    pub there: bool,
    triangles: Vec<Triangle>,
    squares: Vec<Vec<u32>>,
}

/// The triangles of each shape, without size.
fn shapes() -> &'static [Vec<[Vec3; 3]>] {
    static SHAPES: OnceLock<Vec<Vec<[Vec3; 3]>>> = OnceLock::new();
    SHAPES.get_or_init(|| {
        let (vertices, indices, ranges) = build_solid_geometry();
        let at = |i: u32| Vec3::from(vertices[i as usize].position);
        (ranges.iter())
            .map(|r| {
                let range = r.first_index as usize..(r.first_index + r.index_count) as usize;
                let corners = indices[range].chunks_exact(3);
                corners.map(|t| [at(t[0]), at(t[1]), at(t[2])]).collect()
            })
            .collect()
    })
}

impl Obstacles {
    fn empty(mid: DVec2, there: bool) -> Self {
        Self {
            mid,
            there,
            triangles: Vec::new(),
            squares: vec![Vec::new(); (SIDE * SIDE) as usize],
        }
    }

    /// Those around `mid` from the cells that are loaded, once they are.
    pub(crate) fn loaded(objects: &ObjectManager, mid: DVec2, there: bool) -> Option<Self> {
        let cells = objects.cells_of(there, mid - REACH_M, mid + REACH_M, PAD_M)?;
        Some(Self::of(&cells, mid, there))
    }

    /// The same without a renderer. It makes everything anew, which takes a while.
    pub fn build(world: &WorldPack, mid: DVec2, there: bool) -> Self {
        let cells: Vec<Arc<ReadyCell>> = (0..THERE)
            .flat_map(|tier| {
                let tier = if there { tier + THERE } else { tier };
                let reach = REACH_M + PAD_M;
                let (a, b) = (CellId::at(tier, mid - reach), CellId::at(tier, mid + reach));
                (a.y..=b.y).flat_map(move |y| (a.x..=b.x).map(move |x| CellId { tier, x, y }))
            })
            .map(|id| Arc::new(ReadyCell::new(&generate_object_cell(world, id))))
            .collect();
        Self::of(&cells, mid, there)
    }

    fn of(cells: &[Arc<ReadyCell>], mid: DVec2, there: bool) -> Self {
        let mut all = Self::empty(mid, there);
        for c in cells {
            let at = (c.origin - mid).as_vec2().extend(0.0);
            for s in &c.solids {
                let b = s.block();
                let pos = at + b.pos;
                let near = pos.truncate().abs().max_element() < REACH_M as f32 + s.radius;
                if !near || matches!(b.shape, Shape::Vines | Shape::Fronds) {
                    continue;
                }
                let turn = Mat3::from_quat(b.rot);
                let round = b.shape == Shape::Cylinder;
                for t in &shapes()[b.shape as usize] {
                    let corners = t.map(|p| {
                        let wide = if round {
                            // From the radius at the foot to the one at the top.
                            let up = (p.z * 0.5 + 0.5).clamp(0.0, 1.0);
                            Vec2::splat(b.half.x + (b.half.y - b.half.x) * up)
                        } else {
                            b.half.truncate()
                        };
                        pos + turn * (p * wide.extend(b.half.z))
                    });
                    all.add(corners, b.material);
                }
            }
            for p in &c.plants {
                if let Some((foot, radius)) = p.trunk() {
                    all.post(at + foot, radius);
                }
            }
        }
        all
    }

    fn add(&mut self, corners: [Vec3; 3], material: Material) {
        let [a, b, c] = corners;
        let normal = (b - a).cross(c - a).normalize_or_zero();
        let square = |p: Vec2| (p / SQUARE_M).floor().as_ivec2() + SIDE / 2;
        let lo = square(a.min(b).min(c).truncate()).max(IVec2::ZERO);
        let hi = square(a.max(b).max(c).truncate()).min(IVec2::splat(SIDE - 1));
        if normal == Vec3::ZERO || lo.cmpgt(hi).any() {
            return;
        }
        let index = self.triangles.len() as u32;
        self.triangles.push(Triangle {
            corners,
            normal,
            material,
        });
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                self.squares[(x + SIDE * y) as usize].push(index);
            }
        }
    }

    /// A trunk as high as a person needs it.
    fn post(&mut self, foot: Vec3, radius: f32) {
        const N: usize = 6;
        let ring = |k: usize, z: f32| {
            let way = Vec2::from_angle(k as f32 * std::f32::consts::TAU / N as f32);
            foot + (way * radius).extend(z)
        };
        for k in 0..N {
            let (a, b) = (ring(k, -0.5), ring(k + 1, -0.5));
            let (c, d) = (ring(k + 1, 3.0), ring(k, 3.0));
            self.add([a, b, c], Material::Timber);
            self.add([a, c, d], Material::Timber);
        }
    }

    fn near(&self, lo: Vec2, hi: Vec2) -> impl Iterator<Item = &Triangle> {
        let square = |p: Vec2| {
            ((p / SQUARE_M).floor().as_ivec2() + SIDE / 2)
                .clamp(IVec2::ZERO, IVec2::splat(SIDE - 1))
        };
        let (lo, hi) = (square(lo), square(hi));
        (lo.y..=hi.y)
            .flat_map(move |y| (lo.x..=hi.x).map(move |x| (x + SIDE * y) as usize))
            .flat_map(|i| &self.squares[i])
            .map(|i| &self.triangles[*i as usize])
    }

    /// Whether everything within `margin` of this place is known.
    pub fn covers(&self, xy: DVec2, margin: f64) -> bool {
        (xy - self.mid).abs().max_element() + margin < REACH_M
    }

    /// The highest that one can stand on at `xy` without being higher than `top`.
    pub fn floor(&self, xy: DVec2, top: f64) -> Option<f64> {
        self.floor_of(xy, top).map(|f| f.0)
    }

    /// The same with what it is made of.
    pub fn floor_of(&self, xy: DVec2, top: f64) -> Option<(f64, Material)> {
        let p = (xy - self.mid).as_vec2();
        (self.near(p, p))
            .filter(|t| t.normal.z >= FLAT)
            .filter_map(|t| Some((t.height(p)?, t.material)))
            .filter(|(z, _)| *z <= top as f32)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(z, material)| (z as f64, material))
    }

    /// The lowest that is over the head of someone at `xy`, from below or from inside.
    fn above(&self, xy: DVec2, from: f64) -> Option<&Triangle> {
        let p = (xy - self.mid).as_vec2();
        (self.near(p, p))
            .filter(|t| t.normal.z.abs() > 1e-3)
            .filter_map(|t| Some((t.height(p)?, t)))
            .filter(|(z, _)| *z > from as f32)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, t)| t)
    }

    /// Whether this point is in the middle of something solid.
    pub fn is_inside(&self, p: DVec3) -> bool {
        // The first surface above is then the upper side of what is around it.
        self.above(p.truncate(), p.z)
            .is_some_and(|t| t.normal.z > 0.0)
    }

    /// Where someone whose feet are at `xy` and `z` is pushed by what is in their way. `None` if there is no room.
    pub fn push(&self, xy: DVec2, z: f64) -> Option<DVec2> {
        let mut p = (xy - self.mid).as_vec2();
        let mut free = false;
        for _ in 0..6 {
            let mut most = 0.0f32;
            for up in BALLS_M {
                let ball = p.extend(z as f32 + up);
                // What it touches from outside, by how far it is in there; and the nearest way out of a solid that
                // its middle is in.
                let mut worst = (0.0f32, Vec2::ZERO);
                let mut out = (f32::MAX, Vec2::ZERO);
                for t in self.near(p - GIRTH_M, p + GIRTH_M) {
                    let away = ball - t.nearest(ball);
                    let flat = away.truncate();
                    let room = GIRTH_M.powi(2) - away.z.powi(2);
                    if room <= 0.0 || flat.length() >= room.sqrt() {
                        continue;
                    }
                    let lacks = room.sqrt() - flat.length();
                    if (ball - t.corners[0]).dot(t.normal) < 0.0 {
                        let far = flat.length();
                        if far < out.0 {
                            let way = t.normal.truncate().normalize_or_zero();
                            out = (far, way);
                        }
                    } else if lacks > worst.0 {
                        worst = (lacks, flat.normalize_or(t.normal.truncate()));
                    }
                }
                if worst.0 == 0.0 && out.0 < f32::MAX {
                    worst = (out.0 + GIRTH_M, out.1);
                }
                p += worst.1 * (worst.0 + 0.001);
                most = most.max(worst.0);
            }
            if most < 0.004 {
                free = true;
                break;
            }
        }
        free.then(|| self.mid + p.as_dvec2())
    }

    /// How much of the way from one point to another is free for a ball of this radius, `0..=1`.
    pub fn free(&self, from: DVec3, to: DVec3, radius: f64) -> f64 {
        let flat = self.mid.extend(0.0);
        let (a, b) = ((from - flat).as_vec3(), (to - flat).as_vec3());
        let lo = a.min(b).truncate() - radius as f32;
        let hi = a.max(b).truncate() + radius as f32;
        let way = b - a;
        let hit = (self.near(lo, hi))
            .filter_map(|t| t.crossed(a, way, radius as f32))
            .fold(1.0, f32::min);
        hit as f64
    }

    /// Where a ray that goes `way` meets something first, as a share of `way`.
    pub fn hit(&self, from: DVec3, way: DVec3) -> Option<f64> {
        let share = self.free(from, from + way, 0.0);
        (share < 1.0).then_some(share)
    }

    pub fn triangles(&self) -> usize {
        self.triangles.len()
    }
}

impl Triangle {
    /// Its height over or under a point, if it is there.
    fn height(&self, p: Vec2) -> Option<f32> {
        let [a, b, c] = self.corners;
        let side = |a: Vec3, b: Vec3| (b - a).truncate().perp_dot(p - a.truncate());
        let (x, y, z) = (side(a, b), side(b, c), side(c, a));
        let inside = (x >= 0.0 && y >= 0.0 && z >= 0.0) || (x <= 0.0 && y <= 0.0 && z <= 0.0);
        (inside && self.normal.z != 0.0)
            .then(|| a.z - self.normal.truncate().dot(p - a.truncate()) / self.normal.z)
    }

    /// Its point nearest to `p` (Ericson, "Real-Time Collision Detection", 5.1.5).
    fn nearest(&self, p: Vec3) -> Vec3 {
        let [a, b, c] = self.corners;
        let (ab, ac, ap) = (b - a, c - a, p - a);
        let (d1, d2) = (ab.dot(ap), ac.dot(ap));
        if d1 <= 0.0 && d2 <= 0.0 {
            return a;
        }
        let bp = p - b;
        let (d3, d4) = (ab.dot(bp), ac.dot(bp));
        if d3 >= 0.0 && d4 <= d3 {
            return b;
        }
        let vc = d1 * d4 - d3 * d2;
        if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
            return a + ab * (d1 / (d1 - d3));
        }
        let cp = p - c;
        let (d5, d6) = (ab.dot(cp), ac.dot(cp));
        if d6 >= 0.0 && d5 <= d6 {
            return c;
        }
        let vb = d5 * d2 - d1 * d6;
        if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
            return a + ac * (d2 / (d2 - d6));
        }
        let va = d3 * d6 - d5 * d4;
        if va <= 0.0 && d4 >= d3 && d5 >= d6 {
            return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
        }
        let k = 1.0 / (va + vb + vc);
        a + ab * (vb * k) + ac * (vc * k)
    }

    /// The share of `way` at which a ball from `from` touches its plane within its borders, coming from the front.
    fn crossed(&self, from: Vec3, way: Vec3, radius: f32) -> Option<f32> {
        let toward = way.dot(self.normal);
        if toward >= -1e-6 {
            return None;
        }
        let high = (from - self.corners[0]).dot(self.normal);
        if high < 0.0 {
            return None;
        }
        let t = ((radius - high) / toward).max(0.0);
        if t > 1.0 {
            return None;
        }
        let on = from + way * t - self.normal * radius.min(high);
        let near = self.nearest(on).distance(on);
        (near <= radius + 1e-3).then_some(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box given by its corners.
    fn block(o: &mut Obstacles, lo: Vec3, hi: Vec3) {
        let (mid, half) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
        for t in &shapes()[Shape::Box as usize] {
            o.add(t.map(|p| mid + p * half), Material::FieldStone);
        }
    }

    fn yard() -> Obstacles {
        let mut o = Obstacles::empty(DVec2::new(1_000.0, 2_000.0), false);
        // A wall along x, and a stair of five steps up to a platform.
        block(
            &mut o,
            Vec3::new(-10.0, 5.0, 0.0),
            Vec3::new(10.0, 6.0, 4.0),
        );
        for k in 0..5 {
            let (x, z) = (k as f32 * 0.3, 0.2 * (k + 1) as f32);
            block(&mut o, Vec3::new(x, -3.0, 0.0), Vec3::new(9.0, -1.0, z));
        }
        o
    }

    #[test]
    fn walls_stop_and_steps_carry() {
        let o = yard();
        let at = |x: f64, y: f64| o.mid + DVec2::new(x, y);
        // In the open.
        let p = at(0.0, 2.0);
        assert!(o.push(p, 0.0).unwrap().distance(p) < 1e-3);
        assert_eq!(o.floor(p, 1.0), None);
        // Too close to the wall, and a little inside it.
        for y in [4.9, 5.1] {
            let out = o.push(at(-2.0, y), 0.0).unwrap() - o.mid;
            assert!((out.y - (5.0 - GIRTH_M as f64)).abs() < 0.01, "{out}");
            assert!((out.x + 2.0).abs() < 0.01, "{out}");
        }
        // A thin post is passed on the side one comes from.
        let mut o = Obstacles::empty(o.mid, false);
        block(
            &mut o,
            Vec3::new(-0.04, -0.04, 0.0),
            Vec3::new(0.04, 0.04, 3.0),
        );
        for x in [-0.2, -0.06, 0.06, 0.2] {
            let out = o.push(at(x, 0.0), 0.0).unwrap() - o.mid;
            assert!((out.x - 0.31 * x.signum()).abs() < 0.01, "{x}: {out}");
        }
        let o = yard();
        // Up the stairs: each step is the floor of whoever stands on the one before, and none is in the way.
        let mut z = 0.0;
        for k in 0..5 {
            let p = at(0.15 + 0.3 * k as f64, -2.0);
            assert!(o.push(p, z).unwrap().distance(p) < 1e-3, "step {k}");
            z = o.floor(p, z + STEP_M).unwrap();
            assert!((z - 0.2 * (k + 1) as f64).abs() < 1e-4, "step {k}: {z}");
        }
        // The platform itself is in the way of whoever stands before its side.
        assert!(o.push(at(5.0, -0.9), 0.0).unwrap().y - o.mid.y > -0.8);
        assert!(o.is_inside((at(5.0, -2.0)).extend(0.5)));
        assert!(!o.is_inside((at(5.0, -2.0)).extend(1.5)));
    }

    #[test]
    fn a_camera_stays_on_its_side_of_the_wall() {
        let o = yard();
        let from = (o.mid + DVec2::new(0.0, 3.0)).extend(1.6);
        let share = o.free(from, from + DVec3::Y * 4.0, 0.2);
        assert!((share - 1.8 / 4.0).abs() < 0.01, "{share}");
        assert_eq!(o.free(from, from - DVec3::Y * 4.0, 0.2), 1.0);
        assert_eq!(o.hit(from, DVec3::Y * 4.0), Some(0.5));
        // Over the wall.
        let high = from + DVec3::Z * 3.0;
        assert_eq!(o.free(high, high + DVec3::Y * 4.0, 0.2), 1.0);
    }
}
