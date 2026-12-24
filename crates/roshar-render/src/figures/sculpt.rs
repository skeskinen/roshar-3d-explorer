//! Bodies and clothes as solid shapes that flow into each other, turned into meshes that joints carry.
//!
//! Every [`Layer`] is one material: skin, a shirt, a belt. It is a closed solid of its own; where one lies under
//! another its faces are dropped, and where they meet the depth test draws a clean edge.

use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Quat, Vec3};
use rayon::prelude::*;
use roshar_figure::Xf;

/// Surfaces the shader knows; in step with `figure.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Stuff {
    Skin = 0,
    Hair = 1,
    Cloth = 2,
    Leather = 3,
    Metal = 4,
    Eye = 5,
    Shell = 6,
    Wood = 7,
}

#[derive(Clone, Copy, Debug)]
pub enum Form {
    /// A ball of radius `ra` at `a`, one of `rb` at `b`, and all between them.
    Cone {
        a: Vec3,
        b: Vec3,
        ra: f32,
        rb: f32,
    },
    Egg {
        c: Vec3,
        r: Vec3,
        turn: Quat,
    },
    Slab {
        c: Vec3,
        half: Vec3,
        turn: Quat,
        round: f32,
    },
    /// All on the far side of a plane through `c`, in the direction of `n`.
    Beyond {
        c: Vec3,
        n: Vec3,
    },
}

impl Form {
    pub fn distance(&self, p: Vec3) -> f32 {
        match *self {
            Form::Cone { a, b, ra, rb } => {
                let (ba, pa) = (b - a, p - a);
                let l2 = ba.length_squared().max(1e-9);
                let rr = ra - rb;
                let a2 = l2 - rr * rr;
                if a2 <= 0.0 {
                    return (pa.length() - ra).min((p - b).length() - rb);
                }
                let il2 = 1.0 / l2;
                let y = pa.dot(ba);
                let z = y - l2;
                let x2 = (pa * l2 - ba * y).length_squared();
                let (y2, z2) = (y * y * l2, z * z * l2);
                let k = rr.signum() * rr * rr * x2;
                if z.signum() * a2 * z2 > k {
                    (x2 + z2).sqrt() * il2 - rb
                } else if y.signum() * a2 * y2 < k {
                    (x2 + y2).sqrt() * il2 - ra
                } else {
                    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - ra
                }
            }
            Form::Egg { c, r, turn } => {
                let q = turn.inverse() * (p - c);
                let k0 = (q / r).length();
                let k1 = (q / (r * r)).length();
                if k1 < 1e-6 {
                    -r.min_element()
                } else {
                    k0 * (k0 - 1.0) / k1
                }
            }
            Form::Slab {
                c,
                half,
                turn,
                round,
            } => {
                let q = (turn.inverse() * (p - c)).abs() - half + round;
                q.max(Vec3::ZERO).length() + q.max_element().min(0.0) - round
            }
            Form::Beyond { c, n } => (c - p).dot(n),
        }
    }

    /// Thicker by `t` on all sides.
    pub fn grown(self, t: f32) -> Self {
        match self {
            Form::Cone { a, b, ra, rb } => Form::Cone {
                a,
                b,
                ra: ra + t,
                rb: rb + t,
            },
            Form::Egg { c, r, turn } => Form::Egg { c, r: r + t, turn },
            Form::Slab {
                c,
                half,
                turn,
                round,
            } => Form::Slab {
                c,
                half: half + t,
                turn,
                round: (round + t).max(0.0),
            },
            Form::Beyond { c, n } => Form::Beyond { c: c - n * t, n },
        }
    }

    /// Nothing thinner than `least`, or a coarse mesh would lose it.
    fn at_least(self, least: f32) -> Self {
        match self {
            Form::Cone { a, b, ra, rb } => Form::Cone {
                a,
                b,
                ra: ra.max(least),
                rb: rb.max(least),
            },
            Form::Egg { c, r, turn } => Form::Egg {
                c,
                r: r.max(Vec3::splat(least)),
                turn,
            },
            Form::Slab {
                c,
                half,
                turn,
                round,
            } => Form::Slab {
                c,
                half: half.max(Vec3::splat(least)),
                turn,
                round,
            },
            beyond => beyond,
        }
    }

    pub fn mirrored(self) -> Self {
        let m = |v: Vec3| Vec3::new(v.x, -v.y, v.z);
        // A turn seen in a mirror.
        let t = |q: Quat| Quat::from_xyzw(-q.x, q.y, -q.z, q.w);
        match self {
            Form::Cone { a, b, ra, rb } => Form::Cone {
                a: m(a),
                b: m(b),
                ra,
                rb,
            },
            Form::Egg { c, r, turn } => Form::Egg {
                c: m(c),
                r,
                turn: t(turn),
            },
            Form::Slab {
                c,
                half,
                turn,
                round,
            } => Form::Slab {
                c: m(c),
                half,
                turn: t(turn),
                round,
            },
            Form::Beyond { c, n } => Form::Beyond { c: m(c), n: m(n) },
        }
    }

    fn carried(self, by: &Xf) -> Self {
        let m = |v: Vec3| by.pos + by.rot * v;
        match self {
            Form::Cone { a, b, ra, rb } => Form::Cone {
                a: m(a),
                b: m(b),
                ra,
                rb,
            },
            Form::Egg { c, r, turn } => Form::Egg {
                c: m(c),
                r,
                turn: by.rot * turn,
            },
            Form::Slab {
                c,
                half,
                turn,
                round,
            } => Form::Slab {
                c: m(c),
                half,
                turn: by.rot * turn,
                round,
            },
            Form::Beyond { c, n } => Form::Beyond {
                c: m(c),
                n: by.rot * n,
            },
        }
    }

    fn bounds(&self) -> Option<(Vec3, Vec3)> {
        match *self {
            Form::Cone { a, b, ra, rb } => Some(((a - ra).min(b - rb), (a + ra).max(b + rb))),
            Form::Egg { c, r, .. } => Some((c - r.max_element(), c + r.max_element())),
            Form::Slab { c, half, .. } => Some((c - half.length(), c + half.length())),
            Form::Beyond { .. } => None,
        }
    }
}

/// A form that a joint carries, given in the frame of that joint.
#[derive(Clone, Copy, Debug)]
pub struct Blob {
    pub joint: u8,
    pub form: Form,
    /// How far it flows into its neighbours, metres.
    pub blend: f32,
    /// All that the form is not, to cut a band out of a layer.
    pub outside: bool,
}

impl Blob {
    fn distance(&self, p: Vec3) -> f32 {
        let d = self.form.distance(p);
        if self.outside { -d } else { d }
    }
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub stuff: Stuff,
    /// Which of the figure's colours it has.
    pub slot: u8,
    /// 0 for what everyone has, or the number of a piece that a figure may lack.
    pub piece: u8,
    /// Size of the finest mesh cells, metres.
    pub cell: f32,
    /// Not drawn from this level of detail on.
    pub until: usize,
    /// Hangs over both legs as one cloth, and follows them by height and side, not by what is nearest.
    pub drape: bool,
    /// Its cones are thin rods and its slabs plain boxes, each for itself.
    pub rods: bool,
    pub blobs: Vec<Blob>,
    /// Taken away from it, with a crease.
    pub cuts: Vec<Blob>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct FigureVertex {
    /// At rest, in metres.
    pub position: [f32; 3],
    /// And how open the place is to the sky, `0..127`.
    pub normal: [i8; 4],
    pub joints: [u8; 4],
    pub weights: [u8; 4],
    /// Stuff, colour slot, piece, and nothing.
    pub kind: [u8; 4],
}

#[derive(Default)]
pub struct Mesh {
    pub vertices: Vec<FigureVertex>,
    pub indices: Vec<u32>,
}

fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0);
    a.min(b) - h * h / (4.0 * k.max(1e-6))
}

/// A layer whose blobs stand where the joints are at rest.
struct Solid<'a> {
    layer: &'a Layer,
    blobs: Vec<Blob>,
    cuts: Vec<Blob>,
}

impl<'a> Solid<'a> {
    fn new(layer: &'a Layer, rest: &[Xf], cell: f32) -> Self {
        let place = |b: &Blob, least: f32| Blob {
            form: b.form.at_least(least).carried(&rest[b.joint as usize]),
            ..*b
        };
        Self {
            layer,
            blobs: layer.blobs.iter().map(|b| place(b, cell * 0.62)).collect(),
            // Edges sharper than the cells come out ragged.
            cuts: (layer.cuts.iter())
                .map(|b| Blob {
                    blend: b.blend.max(cell * 0.9),
                    ..place(b, 0.0)
                })
                .collect(),
        }
    }

    fn distance(&self, p: Vec3) -> f32 {
        let mut d = f32::MAX;
        for b in &self.blobs {
            let e = b.distance(p);
            d = if d == f32::MAX {
                e
            } else {
                smooth_min(d, e, b.blend)
            };
        }
        for c in &self.cuts {
            d = -smooth_min(-d, c.distance(p), c.blend);
        }
        d
    }

    fn normal(&self, p: Vec3, step: f32) -> Vec3 {
        let d = |v: Vec3| self.distance(p + v) - self.distance(p - v);
        Vec3::new(d(Vec3::X * step), d(Vec3::Y * step), d(Vec3::Z * step))
    }

    /// The joints that carry a point, the most important first.
    fn weights(&self, p: Vec3) -> ([u8; 4], [u8; 4]) {
        // How far the pull of a neighbour reaches over a bend.
        const REACH: f32 = 0.014;
        let near: Vec<(u8, f32)> = (self.blobs.iter())
            .map(|b| (b.joint, b.form.distance(p)))
            .collect();
        let least = near.iter().map(|n| n.1).fold(f32::MAX, f32::min);
        let mut sums: Vec<(u8, f32)> = Vec::new();
        for (joint, d) in near {
            let w = (-(d - least) / REACH).exp();
            match sums.iter_mut().find(|s| s.0 == joint) {
                // The nearest blob of a joint speaks for it, or many small ones would outweigh a big one.
                Some(s) => s.1 = s.1.max(w),
                None => sums.push((joint, w)),
            }
        }
        sums.sort_by(|a, b| b.1.total_cmp(&a.1));
        sums.truncate(3);
        sums.retain(|s| s.1 > 0.03);
        let all: f32 = sums.iter().map(|s| s.1).sum();
        let (mut joints, mut weights) = ([0; 4], [0; 4]);
        let mut left = 255;
        for (i, s) in sums.iter().enumerate().skip(1) {
            joints[i] = s.0;
            weights[i] = (s.1 / all * 255.0).round() as u8;
            left -= weights[i];
        }
        (joints[0], weights[0]) = (sums[0].0, left);
        (joints, weights)
    }

    /// Every cone as a prism of `sides` and every slab as a box, with their normals.
    fn rods(&self, sides: u32) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<Vec3>) {
        let (mut points, mut faces, mut normals) = (Vec::new(), Vec::new(), Vec::new());
        for b in &self.blobs {
            let first = points.len() as u32;
            match b.form {
                Form::Cone { a, b, ra, rb } => {
                    let (u, v) = (b - a).normalize().any_orthonormal_pair();
                    for (c, r) in [(a, ra), (b, rb)] {
                        for k in 0..sides {
                            let (y, x) =
                                (k as f32 * std::f32::consts::TAU / sides as f32).sin_cos();
                            points.push(c + (u * x + v * y) * r);
                            normals.push(u * x + v * y);
                        }
                    }
                    for k in 0..sides {
                        let [p, q] = [first + k, first + (k + 1) % sides];
                        faces.extend([[p, q, q + sides], [p, q + sides, p + sides]]);
                        if k > 1 {
                            let end = first + sides;
                            faces.extend([
                                [first, first + k, first + k - 1],
                                [end, end + k - 1, end + k],
                            ]);
                        }
                    }
                }
                Form::Slab { c, half, turn, .. } => {
                    for k in 0..6u32 {
                        let out = [1.0, -1.0][k as usize % 2];
                        let axis = |k: u32| Vec3::AXES[k as usize % 3];
                        let (n, u) = (axis(k / 2) * out, axis(k / 2 + 1));
                        let v = n.cross(u);
                        let base = first + k * 4;
                        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                            points.push(c + turn * ((n + u * x + v * y) * half));
                            normals.push(turn * n);
                        }
                        faces.extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
                    }
                }
                _ => {}
            }
        }
        (points, faces, normals)
    }

    /// Faces between the cells of a grid (naive surface nets), moved onto the surface.
    fn mesh(&self, cell: f32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut bounds: Option<(Vec3, Vec3)> = None;
        for (lo, hi) in self.blobs.iter().filter_map(|b| b.form.bounds()) {
            let all = bounds.get_or_insert((lo, hi));
            *all = (all.0.min(lo), all.1.max(hi));
        }
        let Some((lo, hi)) = bounds else {
            return Default::default();
        };
        let (lo, hi) = (lo - cell * 3.0, hi + cell * 3.0);
        let n = ((hi - lo) / cell).ceil().as_ivec3() + 1;
        let index = |i: IVec3| (i.x + n.x * (i.y + n.y * i.z)) as usize;
        let at = |i: IVec3| lo + i.as_vec3() * cell;

        // Whole blocks away from the surface need no more than one look.
        const BLOCK: i32 = 6;
        let mut field = vec![1.0f32; (n.x * n.y * n.z) as usize];
        let plane = (n.x * n.y) as usize;
        (field.par_chunks_mut(plane * BLOCK as usize).enumerate()).for_each(|(layer, part)| {
            let z0 = layer as i32 * BLOCK;
            let deep = (part.len() / plane) as i32;
            for y0 in (0..n.y).step_by(BLOCK as usize) {
                for x0 in (0..n.x).step_by(BLOCK as usize) {
                    let b0 = IVec3::new(x0, y0, z0);
                    let mid = at(b0) + cell * (BLOCK - 1) as f32 * 0.5;
                    let d = self.distance(mid);
                    let near = d.abs() < cell * BLOCK as f32 * 1.7;
                    for z in 0..deep {
                        for y in y0..(y0 + BLOCK).min(n.y) {
                            for x in x0..(x0 + BLOCK).min(n.x) {
                                let i = IVec3::new(x, y, z0 + z);
                                part[(x + n.x * (y + n.y * z)) as usize] =
                                    if near { self.distance(at(i)) } else { d };
                            }
                        }
                    }
                }
            }
        });

        let mut points = Vec::new();
        let mut of_cell = vec![u32::MAX; field.len()];
        let corner = |k: i32| IVec3::new(k & 1, k >> 1 & 1, k >> 2 & 1);
        const EDGES: [(i32, i32); 12] = [
            (0, 1),
            (2, 3),
            (4, 5),
            (6, 7),
            (0, 2),
            (1, 3),
            (4, 6),
            (5, 7),
            (0, 4),
            (1, 5),
            (2, 6),
            (3, 7),
        ];
        for z in 0..n.z - 1 {
            for y in 0..n.y - 1 {
                for x in 0..n.x - 1 {
                    let i = IVec3::new(x, y, z);
                    let d: [f32; 8] = std::array::from_fn(|k| field[index(i + corner(k as i32))]);
                    let inside = d.iter().filter(|d| **d < 0.0).count();
                    if inside == 0 || inside == 8 {
                        continue;
                    }
                    let (mut sum, mut count) = (Vec3::ZERO, 0.0);
                    for (a, b) in EDGES {
                        let (da, db) = (d[a as usize], d[b as usize]);
                        if (da < 0.0) != (db < 0.0) {
                            let t = da / (da - db);
                            sum += corner(a).as_vec3().lerp(corner(b).as_vec3(), t);
                            count += 1.0;
                        }
                    }
                    let mut p = at(i) + sum / count * cell;
                    for _ in 0..2 {
                        let step = cell * 0.2;
                        let g = self.normal(p, step) / (2.0 * step);
                        let back = g * (self.distance(p) / g.length_squared().max(0.2));
                        p -= back.clamp_length_max(cell * 0.4);
                    }
                    of_cell[index(i)] = points.len() as u32;
                    points.push(p);
                }
            }
        }

        let mut faces = Vec::new();
        for z in 1..n.z - 1 {
            for y in 1..n.y - 1 {
                for x in 1..n.x - 1 {
                    let i = IVec3::new(x, y, z);
                    let d = field[index(i)];
                    for (along, u, v) in [
                        (IVec3::X, IVec3::Y, IVec3::Z),
                        (IVec3::Y, IVec3::Z, IVec3::X),
                        (IVec3::Z, IVec3::X, IVec3::Y),
                    ] {
                        let e = field[index(i + along)];
                        if (d < 0.0) == (e < 0.0) {
                            continue;
                        }
                        let q = [i - u - v, i - v, i, i - u].map(|c| of_cell[index(c)]);
                        let q = if d < 0.0 { q } else { [q[3], q[2], q[1], q[0]] };
                        // Along the shorter diagonal.
                        let p = q.map(|k| points[k as usize]);
                        if p[0].distance_squared(p[2]) <= p[1].distance_squared(p[3]) {
                            faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
                        } else {
                            faces.extend([[q[1], q[2], q[3]], [q[1], q[3], q[0]]]);
                        }
                    }
                }
            }
        }
        (points, faces)
    }
}

/// Where the surface of `blobs` is, coming from `from` towards `way`.
pub fn hit(blobs: &[Blob], cuts: &[Blob], rest: &[Xf], from: Vec3, way: Vec3) -> Vec3 {
    let layer = Layer {
        stuff: Stuff::Skin,
        slot: 0,
        piece: 0,
        cell: 0.0,
        drape: false,
        rods: false,
        until: 0,
        blobs: blobs.to_vec(),
        cuts: cuts.to_vec(),
    };
    let solid = Solid::new(&layer, rest, 0.0);
    let mut p = from;
    for _ in 0..200 {
        p += way * solid.distance(p) * 0.8;
    }
    p
}

/// The joints that carry a point of a skirt.
fn draped(p: Vec3) -> ([u8; 4], [u8; 4]) {
    use roshar_figure::Joint::*;
    let ease = |from: f32, to: f32, x: f32| {
        let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let left = ease(-0.15, 0.15, p.y);
    let legs = ease(0.98, 0.74, p.z);
    // Cloth hangs behind a bent knee.
    let shin = 0.72 * ease(0.56, 0.16, p.z);
    let byte = |w: f32| (w * 255.0).round() as u8;
    let by_side = |share: f32| [byte(share * left), byte(share * (1.0 - left))];
    let [a, b] = by_side(legs * (1.0 - shin));
    let [c, d] = by_side(shin);
    if shin > 0.0 {
        let joints = [ThighL as u8, ThighR as u8, ShinL as u8, ShinR as u8];
        (joints, [255 - b - c - d, b, c, d])
    } else {
        let joints = [Pelvis as u8, ThighL as u8, ThighR as u8, 0];
        (joints, [255 - a - b, a, b, 0])
    }
}

/// The mesh of all layers with cells `coarse` times as large as the finest, level `level` of detail.
pub fn sculpt(layers: &[Layer], rest: &[Xf], coarse: f32, level: usize) -> Mesh {
    let solids: Vec<Solid> = (layers.iter())
        .filter(|l| level < l.until)
        .map(|l| Solid::new(l, rest, l.cell * coarse))
        .collect();
    let parts: Vec<Mesh> = (solids.par_iter().enumerate())
        .map(|(own, solid)| {
            let cell = solid.layer.cell * coarse;
            let (points, faces, normals) = match solid.layer.rods {
                true => solid.rods([10, 7, 5, 3][level.min(3)]),
                false => {
                    let (points, faces) = solid.mesh(cell);
                    (points, faces, Vec::new())
                }
            };
            let others = || {
                (solids.iter().enumerate())
                    .filter(move |(k, s)| *k != own && s.layer.piece == 0)
                    .map(|(_, s)| s)
            };
            // Under something that is always there.
            let under: Vec<bool> = (points.par_iter())
                .map(|p| {
                    // What hangs loose may show what is beneath.
                    let mut over = others().filter(|s| solid.layer.drape || !s.layer.drape);
                    over.any(|s| s.distance(*p) < -0.35 * cell - 0.002)
                })
                .collect();
            let mut mesh = Mesh::default();
            let mut new = vec![u32::MAX; points.len()];
            let mut kept: Vec<Vec3> = Vec::new();
            for f in faces {
                if f.iter().all(|k| under[*k as usize]) {
                    continue;
                }
                for k in f {
                    let k = k as usize;
                    if new[k] == u32::MAX {
                        new[k] = mesh.vertices.len() as u32;
                        kept.extend(normals.get(k));
                        mesh.vertices.push(FigureVertex {
                            position: points[k].to_array(),
                            ..FigureVertex::zeroed()
                        });
                    }
                    mesh.indices.push(new[k]);
                }
            }
            mesh.vertices.par_iter_mut().enumerate().for_each(|(k, v)| {
                let p = Vec3::from_array(v.position);
                let n = kept.get(k).copied().unwrap_or_else(|| {
                    let step = (cell * 0.35).min(0.004);
                    solid.normal(p, step).normalize_or(Vec3::Z)
                });
                let mut shut = 0.0;
                for (reach, weight) in [(0.012, 0.9), (0.03, 0.6), (0.07, 0.4), (0.14, 0.25)] {
                    let q = p + n * reach;
                    let free = (others().chain([solid]))
                        .map(|s| s.distance(q))
                        .fold(f32::MAX, f32::min);
                    shut += weight * ((reach - free) / reach).clamp(0.0, 1.0);
                }
                let open = (1.0 - shut * 0.6).clamp(0.3, 1.0);
                v.normal = [n.x, n.y, n.z, open].map(|c| (c * 127.0).round() as i8);
                (v.joints, v.weights) = match solid.layer.drape {
                    true => draped(p),
                    false => solid.weights(p),
                };
                let l = solid.layer;
                v.kind = [l.stuff as u8, l.slot, l.piece, 0];
            });
            mesh
        })
        .collect();
    let mut all = Mesh::default();
    for part in parts {
        let base = all.vertices.len() as u32;
        all.vertices.extend(part.vertices);
        all.indices.extend(part.indices.iter().map(|i| i + base));
    }
    all
}
