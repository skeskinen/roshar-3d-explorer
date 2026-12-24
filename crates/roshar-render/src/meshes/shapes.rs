//! Procedural 3D architectural and geological solid meshes (one per `Shape`).
//!
//! Every shape is unit-scaled in `[-1..1]^3` centered around the origin so
//! instancing with `Solid::half` produces exact world dimensions in metres.

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{Vec2, Vec3};
use roshar_gen::{ROOF_HALF_M, ROOF_M, overhang, windblade};
use roshar_pack::Shape;

use super::{SolidBuilder, SolidVertex};

pub(super) fn append_shape(b: &mut SolidBuilder, shape: Shape) {
    match shape {
        Shape::Box => build_box(b),
        Shape::Cylinder => build_cylinder(b),
        Shape::Rock => build_rock(b, 2),
        Shape::StormWedge => build_storm_wedge(b),
        Shape::Dome => build_dome(b),
        Shape::GableHouse => build_gable_house(b),
        Shape::OathgateRing => build_oathgate_ring(b),
        Shape::SteppedTier => build_stepped_tier(b),
        Shape::Fin => build_fin(b),
        Shape::GableRoof => build_pitched_roof(b, 1.0),
        Shape::HipRoof => build_pitched_roof(b, 0.45),
        Shape::Battlement => build_battlement(b),
        Shape::Hull => build_hull(b),
        Shape::Sail => build_sail(b),
        Shape::Arch => build_arch(b),
        Shape::Quarter => build_quarter(b),
        Shape::Pane => build_pane(b),
        Shape::Balustrade => build_balustrade(b),
        Shape::Bulb => build_turned(b, &BULB, 12.0, 0.022),
        Shape::Cupola => build_turned(b, &CUPOLA, 24.0, 0.010),
        Shape::Overhang => build_overhang(b),
        Shape::Blade0 => build_windblade(b, 0),
        Shape::Blade1 => build_windblade(b, 1),
        Shape::Blade2 => build_windblade(b, 2),
        Shape::Blade3 => build_windblade(b, 3),
        Shape::Vines => build_vines(b),
        Shape::Fronds => build_fronds(b),
        Shape::Coral => build_coral(b),
        Shape::LeeRoof => build_lee_roof(b),
    }
}

/// 28: One slope down to +x, and a rounded crest over the wall at -x.
fn build_lee_roof(b: &mut SolidBuilder) {
    const PROFILE: [(f32, f32); 8] = [
        (-1.0, -1.0),
        (-1.0, 0.30),
        (-0.95, 0.68),
        (-0.82, 0.92),
        (-0.62, 1.0),
        (-0.36, 0.92),
        (1.0, -0.86),
        (1.0, -1.0),
    ];
    let normal = |i: usize| {
        let (p, q) = (PROFILE[i], PROFILE[i + 1]);
        // As steep as they are at the usual height, half that of the width.
        Vec3::new((p.1 - q.1) * 0.5, 0.0, q.0 - p.0).normalize()
    };
    let corner = |i: usize| match i {
        0 => normal(0),
        i if i >= PROFILE.len() - 2 => normal(i.min(PROFILE.len() - 2)),
        i => (normal(i - 1) + normal(i)).normalize(),
    };
    let mut along = 0.0;
    for i in 0..PROFILE.len() - 1 {
        let (p, q) = (PROFILE[i], PROFILE[i + 1]);
        let next = along + Vec2::new(p.0, p.1 * 0.5).distance(Vec2::new(q.0, q.1 * 0.5));
        let (n, m) = match i {
            0..=5 => (corner(i), if i == 5 { normal(5) } else { corner(i + 1) }),
            _ => (normal(i), normal(i)),
        };
        b.push_smooth_quad(
            [
                Vec3::new(p.0, -1.0, p.1),
                Vec3::new(q.0, -1.0, q.1),
                Vec3::new(q.0, 1.0, q.1),
                Vec3::new(p.0, 1.0, p.1),
            ],
            [n, m, m, n],
            [
                Vec2::new(0.0, along),
                Vec2::new(0.0, next),
                Vec2::new(2.0, next),
                Vec2::new(2.0, along),
            ],
        );
        along = next;
    }
    // The underside, seen where the roof hangs over.
    b.push_quad(
        [
            Vec3::new(-1.0, -1.0, -1.0),
            Vec3::new(1.0, -1.0, -1.0),
            Vec3::new(1.0, 1.0, -1.0),
            Vec3::new(-1.0, 1.0, -1.0),
        ],
        Vec3::NEG_Z,
        [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
    );
    for y in [-1.0f32, 1.0] {
        let at = |(x, z): (f32, f32)| (Vec3::new(x, y, z), Vec2::new(x, -z * 0.5));
        let mid = at((-0.2, -1.0));
        for w in PROFILE.windows(2) {
            let (p, q) = (at(w[0]), at(w[1]));
            b.push_tri(mid.0, p.0, q.0, Vec3::Y * y, [mid.1, p.1, q.1]);
        }
    }
}

/// 25: Strands of leaves, seen from -y only since they hang against a wall.
fn build_vines(b: &mut SolidBuilder) {
    const STRANDS: usize = 12;
    const PARTS: usize = 5;
    let rand = |i: usize, k: usize| {
        let v = ((i * 37 + k * 101) as f32 * 12.9898).sin() * 43_758.547;
        v - v.floor()
    };
    let uv = |p: Vec3| Vec2::new(p.x, p.z) * 0.5;
    for i in 0..STRANDS {
        let x0 = ((i as f32 + 0.8 * rand(i, 0)) / STRANDS as f32) * 1.8 - 0.9;
        let top = 1.0 - 0.25 * rand(i, 1);
        // Few reach all the way down.
        let foot = match i % 4 {
            1 => -1.0,
            _ => -0.8 + 1.3 * rand(i, 2),
        };
        let at = |t: f32| {
            let sway = (0.03 + 0.06 * rand(i, 4)) * (t * 6.0 + i as f32 * 2.1).sin();
            Vec3::new(
                (x0 + sway).clamp(-0.93, 0.93),
                0.5 - 0.6 * t * rand(i, 3),
                top + (foot - top) * t,
            )
        };
        for k in 0..PARTS {
            let (p, q) = (
                at(k as f32 / PARTS as f32),
                at((k + 1) as f32 / PARTS as f32),
            );
            let w = Vec3::X * 0.006;
            let corners = [p - w, p + w, q + w, q - w];
            b.push_quad(corners, Vec3::NEG_Y, corners.map(uv));
        }
        let leaves = ((top - foot) * 21.0) as usize;
        for k in 0..leaves {
            let t = (k as f32 + rand(i, k + 7)) / leaves as f32;
            let p = at(t);
            let side = if rand(i, k + 90) < 0.5 { 1.0 } else { -1.0 };
            // Fuller above, bare at the tips.
            let size = (0.6 + 0.7 * rand(i, k + 41)) * (1.2 - 0.6 * t);
            let (x, y) = (0.085 * side * size, -0.9 * size.min(1.0));
            let corners = [
                p,
                Vec3::new(p.x + x * 0.75, y * 0.5, p.z + 0.010 * size),
                Vec3::new(p.x + x, y, p.z - 0.044 * size),
                Vec3::new(p.x + x * 0.25, y * 0.6, p.z - 0.038 * size),
            ]
            .map(|v| v.clamp(Vec3::NEG_ONE, Vec3::ONE));
            let normal = Vec3::new(0.25 * side, -1.0, 0.7);
            b.push_quad(corners, normal, corners.map(uv));
        }
    }
}

/// 26: Leaves that rise from the middle of the foot and bow outwards, each folded along its rib.
fn build_fronds(b: &mut SolidBuilder) {
    const LEAVES: usize = 11;
    const PARTS: usize = 5;
    for i in 0..LEAVES {
        let own = |k: usize| {
            let v = ((i * 53 + k * 97) as f32 * 12.9898).sin() * 43_758.547;
            v - v.floor()
        };
        let a = (i as f32 + 0.5 * own(0)) / LEAVES as f32 * TAU * 2.0;
        let out = Vec2::from_angle(a);
        let side = out.perp().extend(0.0);
        // The outer leaves lie lower.
        let inner = i as f32 / LEAVES as f32;
        let (far, top) = (
            0.92 - 0.55 * inner,
            0.9 + 0.95 * inner * (0.8 + 0.2 * own(1)),
        );
        let rib = |t: f32| {
            let r = 0.05 + (far - 0.05) * t.powf(1.5);
            (out * r).extend(-1.0 + top * (1.0 - (1.0 - t).powf(1.7)))
        };
        let wide = |t: f32| 0.13 * (t * PI * 0.94 + 0.12).sin().max(0.0).powf(0.8);
        for k in 0..PARTS {
            let (t0, t1) = (k as f32 / PARTS as f32, (k + 1) as f32 / PARTS as f32);
            let (p, q) = (rib(t0), rib(t1));
            let up = side.cross(q - p).normalize();
            for s in [-1.0f32, 1.0] {
                let edge = |c: Vec3, t: f32| c + (side * s + up * 0.45) * wide(t);
                let corners =
                    [p, q, edge(q, t1), edge(p, t0)].map(|v| v.clamp(Vec3::NEG_ONE, Vec3::ONE));
                let uv = [(0.0, t0), (0.0, t1), (0.2, t1), (0.2, t0)].map(|(u, v)| Vec2::new(u, v));
                let normal = (up - side * s * 0.45).normalize();
                b.push_quad(corners, normal, uv);
                b.push_quad(corners, -normal, uv);
            }
        }
    }
}

/// 27: A stem that forks again and again, every twig ending in a point.
fn build_coral(b: &mut SolidBuilder) {
    fn grow(b: &mut SolidBuilder, from: Vec3, way: Vec3, long: f32, r: f32, left: u32, seed: u32) {
        let own = |k: u32| {
            let v = ((seed * 31 + k * 71) as f32 * 12.9898).sin() * 43_758.547;
            v - v.floor()
        };
        let to = from + way * long;
        let tip = if left == 0 { 0.004 } else { r * 0.68 };
        let sides = if left >= 2 { 6 } else { 4 };
        let x = way.any_orthonormal_vector();
        let y = way.cross(x);
        for i in 0..sides {
            let ring = |i: usize| {
                let (s, c) = (i as f32 / sides as f32 * TAU).sin_cos();
                x * c + y * s
            };
            let (n0, n1) = (ring(i), ring(i + 1));
            let corners = [from + n0 * r, from + n1 * r, to + n1 * tip, to + n0 * tip];
            let v = [0.0, 0.0, 0.5, 0.5];
            let u = [i, i + 1, i + 1, i].map(|k| k as f32 / sides as f32);
            let uvs = std::array::from_fn(|k| Vec2::new(u[k], v[k]));
            b.push_smooth_quad(corners, [n0, n1, n1, n0], uvs);
        }
        if left == 0 {
            return;
        }
        let forks = if left == 3 { 4 } else { 3 };
        for i in 0..forks {
            let a = (i as f32 + 0.6 * own(i)) / forks as f32 * TAU;
            let lean = 0.50 + 0.35 * own(i + 9);
            let next = (way + (x * a.cos() + y * a.sin()) * lean + Vec3::Z * 0.22).normalize();
            let start = from + way * long * (0.98 - 0.22 * own(i + 5) * (i > 0) as u32 as f32);
            grow(
                b,
                start,
                next,
                long * (0.62 + 0.2 * own(i + 3)),
                r * 0.62,
                left - 1,
                seed * 7 + i + 1,
            );
        }
    }
    let first = b.vertices.len();
    grow(b, Vec3::NEG_Z, Vec3::Z, 0.62, 0.075, 3, 1);
    // Fill the unit box.
    let grown = &mut b.vertices[first..];
    let wide = grown
        .iter()
        .map(|v| v.position[0].hypot(v.position[1]))
        .fold(0.0, f32::max);
    let top = grown.iter().map(|v| v.position[2]).fold(-1.0, f32::max);
    for v in grown {
        v.position[0] /= wide;
        v.position[1] /= wide;
        v.position[2] = (v.position[2] + 1.0) / (top + 1.0) * 2.0 - 1.0;
    }
}

/// 21 to 24: A whole windblade, smooth from end to end. Its crest is open between the flanks for a hand's width
/// at most, which a narrow strip closes.
fn build_windblade(b: &mut SolidBuilder, shape: usize) {
    const COLS: usize = 56;
    const ROWS: usize = 10;
    let along = |i: usize| i as f32 / COLS as f32 * 2.0 - 1.0;
    let up = |k: usize| k as f32 / ROWS as f32;
    let uv = |i: usize, k: usize| Vec2::new(along(i), 1.0 - up(k));
    for side in [-1.0, 1.0] {
        let normal = |i: usize, k: usize| {
            let at = |x: f32, t: f32| windblade(shape, x.clamp(-1.0, 1.0), t.clamp(0.0, 1.0), side);
            let (x, t) = (along(i), up(k));
            let run = at(x + 0.01, t) - at(x - 0.01, t);
            let rise = at(x, t + 0.03) - at(x, t - 0.03);
            (run.cross(rise) * -side).normalize_or(Vec3::Y * side)
        };
        for (i, k) in (0..COLS).flat_map(|i| (0..ROWS).map(move |k| (i, k))) {
            let q = [(i, k), (i + 1, k), (i + 1, k + 1), (i, k + 1)];
            b.push_smooth_quad(
                q.map(|(i, k)| windblade(shape, along(i), up(k), side)),
                q.map(|(i, k)| normal(i, k)),
                q.map(|(i, k)| uv(i, k)),
            );
        }
    }
    for i in 0..COLS {
        let at = |i: usize, side: f32| windblade(shape, along(i), 1.0, side);
        b.push_quad(
            [at(i, -1.0), at(i + 1, -1.0), at(i + 1, 1.0), at(i, 1.0)],
            Vec3::Z,
            [uv(i, ROWS), uv(i + 1, ROWS), uv(i + 1, ROWS), uv(i, ROWS)],
        );
    }
    for (i, out) in [(0, -1.0), (COLS, 1.0)] {
        for k in 0..ROWS {
            let at = |k: usize, side: f32| windblade(shape, along(i), up(k), side);
            b.push_quad(
                [at(k, -1.0), at(k, 1.0), at(k + 1, 1.0), at(k + 1, -1.0)],
                Vec3::X * out,
                [uv(i, k), uv(i, k), uv(i, k + 1), uv(i, k + 1)],
            );
        }
    }
}

/// 20: The roof of Rall Elorim, faceted as other rock.
fn build_overhang(b: &mut SolidBuilder) {
    const TILES: f32 = 1.9;
    type Sheet = (usize, usize, f32, fn(f32, f32) -> Vec3);
    let half = Vec3::new(ROOF_M, ROOF_M, ROOF_HALF_M);
    // Seen from under the roof, from above it, and from before it; the third number turns them that way.
    let sheets: [Sheet; 3] = [
        (150, 80, 1.0, |s, t| overhang(s, t, 0.0)),
        (110, 36, -1.0, |s, t| overhang(s, t, 1.0)),
        (150, 6, -1.0, |s, t| overhang(s, 0.0, t)),
    ];
    for (cols, rows, side, at) in sheets {
        let q = |i: usize, k: usize| at(i as f32 / cols as f32 * 2.0 - 1.0, k as f32 / rows as f32);
        for (i, k) in (0..cols).flat_map(|i| (0..rows).map(move |k| (i, k))) {
            let c = [q(i, k), q(i + 1, k), q(i + 1, k + 1), q(i, k + 1)];
            for t in [[c[0], c[1], c[2]], [c[0], c[2], c[3]]] {
                let n = (t[1] - t[0]).cross(t[2] - t[0]) * side;
                if n.length_squared() < 1e-14 {
                    continue;
                }
                let way = (n / half).normalize().abs();
                let uv = t.map(|p| {
                    let up = p.z * ROOF_HALF_M / ROOF_M;
                    let flat = match way.z > 0.6 {
                        true => Vec2::new(p.x, p.y),
                        false if way.x > way.y => Vec2::new(p.y, up),
                        false => Vec2::new(p.x, up),
                    };
                    flat * TILES
                });
                b.push_tri(t[0], t[1], t[2], n, uv);
            }
        }
    }
}

/// 0: Unit cube `[-1..1]^3` with crisp face normals & upright wall UVs.
fn build_box(b: &mut SolidBuilder) {
    b.push_aabb(Vec3::splat(-1.0), Vec3::splat(1.0), 1.0);
}

/// 1: Smooth 16-segment upright cylinder (`z in [-1..1]`, radius 1.0).
fn build_cylinder(b: &mut SolidBuilder) {
    b.push_frustum(-1.0, 1.0, 1.0, 1.0, 16, true, true, 2.0);
}

/// Faces along which the stone broke: their direction and distance from the middle.
const BROKEN: [(Vec3, f32); 11] = [
    (Vec3::new(0.62, 0.35, 0.70), 0.72),
    (Vec3::new(-0.74, 0.42, 0.52), 0.78),
    (Vec3::new(0.12, -0.70, 0.70), 0.80),
    (Vec3::new(-0.22, -0.15, -0.96), 0.66),
    (Vec3::new(0.93, -0.30, 0.20), 0.84),
    (Vec3::new(-0.50, -0.80, -0.30), 0.74),
    (Vec3::new(0.20, 0.95, -0.22), 0.80),
    (Vec3::new(-0.97, -0.15, 0.10), 0.86),
    (Vec3::new(-0.15, 0.10, 0.98), 0.70),
    (Vec3::new(0.60, 0.45, -0.66), 0.78),
    (Vec3::new(0.55, -0.62, -0.56), 0.88),
];

/// The surface of a boulder in a direction: a ball that lost its sides, its edges worn round.
fn rock_at(dir: Vec3) -> Vec3 {
    let mut r = 1.0_f32;
    for (face, d) in BROKEN {
        let along = dir.dot(face.normalize());
        if along > 0.15 {
            let cut = d / along;
            // How round the edge is.
            let k = 0.09;
            let h = (0.5 + 0.5 * (cut - r) / k).clamp(0.0, 1.0);
            r = cut * (1.0 - h) + r * h - k * h * (1.0 - h);
        }
    }
    let lumps = noise3d(dir * 2.3 + Vec3::new(3.1, 1.7, 5.3)) - 0.5;
    let dents = noise3d(dir * 5.9 + Vec3::new(11.3, 7.9, 2.4)) - 0.5;
    dir * (r * (1.0 + 0.16 * lumps + 0.07 * dents))
}

/// 2: A boulder; `splits` says how finely the ball it is made of is divided. Its normals are those of
/// the true surface, so that a coarse one looks like a fine one.
pub(super) fn build_rock(b: &mut SolidBuilder, splits: usize) {
    let phi = (1.0 + 5.0_f32.sqrt()) * 0.5;
    let mut verts: Vec<Vec3> = vec![
        Vec3::new(-1.0, phi, 0.0),
        Vec3::new(1.0, phi, 0.0),
        Vec3::new(-1.0, -phi, 0.0),
        Vec3::new(1.0, -phi, 0.0),
        Vec3::new(0.0, -1.0, phi),
        Vec3::new(0.0, 1.0, phi),
        Vec3::new(0.0, -1.0, -phi),
        Vec3::new(0.0, 1.0, -phi),
        Vec3::new(phi, 0.0, -1.0),
        Vec3::new(phi, 0.0, 1.0),
        Vec3::new(-phi, 0.0, -1.0),
        Vec3::new(-phi, 0.0, 1.0),
    ]
    .into_iter()
    .map(Vec3::normalize)
    .collect();

    let mut tris: Vec<[usize; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];

    for _ in 0..splits {
        let mut mid_cache: HashMap<(usize, usize), usize> = HashMap::new();
        let mut midpoint = |a: usize, c: usize, vs: &mut Vec<Vec3>| -> usize {
            let key = if a < c { (a, c) } else { (c, a) };
            if let Some(&idx) = mid_cache.get(&key) {
                return idx;
            }
            let idx = vs.len();
            vs.push((vs[a] + vs[c]).normalize());
            mid_cache.insert(key, idx);
            idx
        };
        let mut next = Vec::with_capacity(tris.len() * 4);
        for [i0, i1, i2] in tris {
            let a = midpoint(i0, i1, &mut verts);
            let c = midpoint(i1, i2, &mut verts);
            let d = midpoint(i2, i0, &mut verts);
            next.push([i0, a, d]);
            next.push([i1, c, a]);
            next.push([i2, d, c]);
            next.push([a, c, d]);
        }
        tris = next;
    }

    // The same for every fineness: the furthest point of the surface along any axis, about.
    let scale = 0.98 / 0.95;
    let pts: Vec<Vec3> = verts.iter().map(|&dir| rock_at(dir) * scale).collect();
    let normals: Vec<Vec3> = (verts.iter())
        .map(|&dir| {
            let (side, up) = dir.any_orthonormal_pair();
            let slope = |t: Vec3| {
                rock_at((dir + t * 0.05).normalize()) - rock_at((dir - t * 0.05).normalize())
            };
            slope(side).cross(slope(up)).normalize_or(dir)
        })
        .collect();

    let from = b.indices.len();
    for &tri in &tris {
        let [p0, p1, p2] = tri.map(|i| pts[i]);
        let face = (p1 - p0).cross(p2 - p0).normalize_or(Vec3::Z);
        let face = if face.dot(p0 + p1 + p2) < 0.0 {
            -face
        } else {
            face
        };
        let base = b.vertices.len() as u32;
        for i in tri {
            b.vertices.push(SolidVertex {
                position: pts[i].into(),
                normal: normals[i].into(),
                uv: triplanar_uv(pts[i], face).into(),
            });
        }
        b.indices.extend([base, base + 1, base + 2]);
    }
    b.fix_winding(from);
}

/// 3: Iconic Roshar storm-resistant building (`StormWedge`)!
/// Highstorms strike from the EAST (`+X`): the `+X` face sweeps down in a
/// two-segment aerodynamic ramp with flanking buttress ribs; the sheltered
/// `-X` western face rises steeply with a protective overhang eave and recessed doorway.
fn build_storm_wedge(b: &mut SolidBuilder) {
    // Cross-section profile in the (x, z) plane, extruded along y in [-0.94, 0.94]:
    // Sheltered west base -> west eave -> crest -> mid eastern slope -> low eastern toe -> east base
    let profile: [(f32, f32); 6] = [
        (-0.95, -1.0), // 0: SW/NW ground corner
        (-0.95, 0.88), // 1: West wall top under eave
        (-0.74, 1.00), // 2: Western peak crest
        (-0.26, 0.96), // 3: Flat-ish ridge top
        (0.46, 0.24),  // 4: Mid aerodynamic eastern ramp
        (1.00, -0.44), // 5: Low eastern stormwall nose
    ];
    let east_base = (1.00, -1.0);
    let y0 = -0.94;
    let y1 = 0.94;

    // Extruded perimeter loop: profile[0..6] + east_base
    let ring: [(f32, f32); 7] = [
        profile[0], profile[1], profile[2], profile[3], profile[4], profile[5], east_base,
    ];

    for i in 0..ring.len() {
        let (ax, az) = ring[i];
        let (bx, bz) = ring[(i + 1) % ring.len()];
        let edge = Vec2::new(bx - ax, bz - az);
        // Outward normal in XZ plane (clockwise ring -> outward is (-dz, dx))
        let out_xz = Vec2::new(-edge.y, edge.x).normalize_or(Vec2::Y);
        let normal = Vec3::new(out_xz.x, 0.0, out_xz.y);
        let seg_len = edge.length().max(0.1);

        b.push_quad(
            [
                Vec3::new(ax, y0, az),
                Vec3::new(ax, y1, az),
                Vec3::new(bx, y1, bz),
                Vec3::new(bx, y0, bz),
            ],
            normal,
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(1.0, seg_len * 0.65),
                Vec2::new(0.0, seg_len * 0.65),
            ],
        );
    }

    // North (+Y) and South (-Y) end walls triangulated cleanly as a fan from interior centroid
    let centroid = Vec2::new(-0.08, -0.10);
    for (y, normal) in [(y0, Vec3::NEG_Y), (y1, Vec3::Y)] {
        for i in 0..ring.len() {
            let (ax, az) = ring[i];
            let (bx, bz) = ring[(i + 1) % ring.len()];
            let p0 = Vec3::new(centroid.x, y, centroid.y);
            let p1 = Vec3::new(ax, y, az);
            let p2 = Vec3::new(bx, y, bz);
            let uv = |x: f32, z: f32| Vec2::new((x + 1.0) * 0.5, (1.0 - z) * 0.5);
            b.push_tri(
                p0,
                p1,
                p2,
                normal,
                [uv(centroid.x, centroid.y), uv(ax, az), uv(bx, bz)],
            );
        }
    }

    // Western sheltered overhanging eave lip projecting out to x = -1.0
    b.push_aabb(
        Vec3::new(-1.00, -1.00, 0.80),
        Vec3::new(-0.74, 1.00, 0.94),
        0.75,
    );

    // Sheltered western doorway flanking pilasters creating a recessed porch niche
    b.push_aabb(
        Vec3::new(-1.00, -0.58, -1.00),
        Vec3::new(-0.90, -0.36, 0.28),
        0.6,
    );
    b.push_aabb(
        Vec3::new(-1.00, 0.36, -1.00),
        Vec3::new(-0.90, 0.58, 0.28),
        0.6,
    );
    // Heavy stone lintel over recessed western doorway
    b.push_aabb(
        Vec3::new(-1.00, -0.60, 0.24),
        Vec3::new(-0.90, 0.60, 0.40),
        0.6,
    );

    // Flanking stone storm-buttress ribs along the north & south sides of the eastern slope
    for side in [-1.0_f32, 1.0_f32] {
        let by0 = if side < 0.0 { -1.0 } else { 0.86 };
        let by1 = if side < 0.0 { -0.86 } else { 1.0 };
        b.push_aabb(
            Vec3::new(-0.10, by0, -1.0),
            Vec3::new(0.92, by1, -0.25),
            0.7,
        );
    }
}

/// 4: Makabaki architectural stone drum + cornice + graceful ribbed dome & finial.
fn build_dome(b: &mut SolidBuilder) {
    const SEG: u32 = 16;
    // Lower stone plinth base
    b.push_frustum(-1.0, -0.78, 1.00, 0.96, SEG, true, true, 2.0);
    // Main octagonal/cylindrical pavilion drum wall
    b.push_frustum(-0.78, -0.06, 0.94, 0.94, SEG, false, false, 2.0);
    // Projecting molded cornice ring
    b.push_frustum(-0.06, 0.04, 1.00, 1.00, SEG, true, true, 2.0);

    // Graceful slightly pointed hemispherical dome (`z in [0.02, 0.92]`, 6 latitude rings)
    let rings: [(f32, f32); 7] = [
        (0.02, 0.92),
        (0.20, 0.89),
        (0.39, 0.80),
        (0.56, 0.66),
        (0.71, 0.47),
        (0.83, 0.24),
        (0.92, 0.05),
    ];
    let from = b.indices.len();
    let base = b.vertices.len() as u32;
    for (ri, &(z, r)) in rings.iter().enumerate() {
        let v = 1.0 - ri as f32 / (rings.len() - 1) as f32;
        for si in 0..=SEG {
            let frac = si as f32 / SEG as f32;
            let ang = frac * TAU;
            let (s, c) = ang.sin_cos();
            // Subtle architectural ribbing on the dome
            let rib = 1.0 + 0.028 * (ang * 8.0).cos();
            let rr = r * rib;
            let pos = Vec3::new(c * rr, s * rr, z);
            let n = Vec3::new(c * r, s * r, (z - 0.02).max(0.05) * 0.95).normalize_or(Vec3::Z);
            b.vertices.push(SolidVertex {
                position: pos.into(),
                normal: n.into(),
                uv: [frac * 2.0, v],
            });
        }
    }
    let stride = SEG + 1;
    for ri in 0..(rings.len() as u32 - 1) {
        for si in 0..SEG {
            let a = base + ri * stride + si;
            let c = a + 1;
            let d = a + stride;
            let e = d + 1;
            b.indices.extend([a, c, e, a, e, d]);
        }
    }
    b.fix_winding(from);

    // Slender crown finial spire up to z = 1.0
    b.push_frustum(0.90, 1.00, 0.08, 0.01, 8, false, true, 1.0);
}

/// 5: Sheltered Shinovar / Purelake cottage with stone foundation, walls,
/// overhanging pitched gable roof, and hearth chimney.
fn build_gable_house(b: &mut SolidBuilder) {
    // Ground foundation plinth
    b.push_aabb(
        Vec3::new(-0.90, -0.92, -1.00),
        Vec3::new(0.90, 0.92, -0.78),
        1.0,
    );
    // Main rectangular cottage walls
    b.push_aabb(
        Vec3::new(-0.84, -0.86, -0.78),
        Vec3::new(0.84, 0.86, 0.16),
        1.0,
    );

    // Triangular gable walls on +Y (north) and -Y (south) ends (ridge runs along Y)
    let eave_z = 0.16;
    let peak_z = 0.92;
    b.push_tri(
        Vec3::new(-0.84, -0.86, eave_z),
        Vec3::new(0.84, -0.86, eave_z),
        Vec3::new(0.0, -0.86, peak_z),
        Vec3::NEG_Y,
        [
            Vec2::new(0.0, 0.5),
            Vec2::new(1.0, 0.5),
            Vec2::new(0.5, 0.0),
        ],
    );
    b.push_tri(
        Vec3::new(0.84, 0.86, eave_z),
        Vec3::new(-0.84, 0.86, eave_z),
        Vec3::new(0.0, 0.86, peak_z),
        Vec3::Y,
        [
            Vec2::new(0.0, 0.5),
            Vec2::new(1.0, 0.5),
            Vec2::new(0.5, 0.0),
        ],
    );

    // Thick overhanging pitched roof slabs (ridge along Y, eaves overhanging to ±1.0)
    let roof_y0 = -1.00;
    let roof_y1 = 1.00;
    let roof_eave_x = 1.00;
    let roof_eave_z = 0.06;
    let roof_peak_z = 1.00;
    let thick = 0.10;

    // East (+X) roof slope top + underside
    let east_n = Vec3::new(roof_peak_z - roof_eave_z, 0.0, roof_eave_x).normalize();
    b.push_quad(
        [
            Vec3::new(0.0, roof_y0, roof_peak_z),
            Vec3::new(roof_eave_x, roof_y0, roof_eave_z),
            Vec3::new(roof_eave_x, roof_y1, roof_eave_z),
            Vec3::new(0.0, roof_y1, roof_peak_z),
        ],
        east_n,
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(1.0, 0.0),
        ],
    );
    b.push_quad(
        [
            Vec3::new(0.0, roof_y1, roof_peak_z - thick),
            Vec3::new(roof_eave_x, roof_y1, roof_eave_z - thick),
            Vec3::new(roof_eave_x, roof_y0, roof_eave_z - thick),
            Vec3::new(0.0, roof_y0, roof_peak_z - thick),
        ],
        -east_n,
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(1.0, 0.0),
        ],
    );

    // West (-X) roof slope top + underside
    let west_n = Vec3::new(-(roof_peak_z - roof_eave_z), 0.0, roof_eave_x).normalize();
    b.push_quad(
        [
            Vec3::new(-roof_eave_x, roof_y0, roof_eave_z),
            Vec3::new(0.0, roof_y0, roof_peak_z),
            Vec3::new(0.0, roof_y1, roof_peak_z),
            Vec3::new(-roof_eave_x, roof_y1, roof_eave_z),
        ],
        west_n,
        [
            Vec2::new(0.0, 1.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
        ],
    );
    b.push_quad(
        [
            Vec3::new(-roof_eave_x, roof_y1, roof_eave_z - thick),
            Vec3::new(0.0, roof_y1, roof_peak_z - thick),
            Vec3::new(0.0, roof_y0, roof_peak_z - thick),
            Vec3::new(-roof_eave_x, roof_y0, roof_eave_z - thick),
        ],
        -west_n,
        [
            Vec2::new(0.0, 1.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
        ],
    );

    // Roof fascia edges (eaves & gable trim)
    b.push_quad(
        [
            Vec3::new(roof_eave_x, roof_y0, roof_eave_z - thick),
            Vec3::new(roof_eave_x, roof_y1, roof_eave_z - thick),
            Vec3::new(roof_eave_x, roof_y1, roof_eave_z),
            Vec3::new(roof_eave_x, roof_y0, roof_eave_z),
        ],
        Vec3::X,
        [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
    );
    b.push_quad(
        [
            Vec3::new(-roof_eave_x, roof_y1, roof_eave_z - thick),
            Vec3::new(-roof_eave_x, roof_y0, roof_eave_z - thick),
            Vec3::new(-roof_eave_x, roof_y0, roof_eave_z),
            Vec3::new(-roof_eave_x, roof_y1, roof_eave_z),
        ],
        Vec3::NEG_X,
        [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
    );
    // Gable verge edges on ±Y
    for (y, n) in [(roof_y0, Vec3::NEG_Y), (roof_y1, Vec3::Y)] {
        b.push_quad(
            [
                Vec3::new(0.0, y, roof_peak_z - thick),
                Vec3::new(roof_eave_x, y, roof_eave_z - thick),
                Vec3::new(roof_eave_x, y, roof_eave_z),
                Vec3::new(0.0, y, roof_peak_z),
            ],
            n,
            [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
        );
        b.push_quad(
            [
                Vec3::new(-roof_eave_x, y, roof_eave_z - thick),
                Vec3::new(0.0, y, roof_peak_z - thick),
                Vec3::new(0.0, y, roof_peak_z),
                Vec3::new(-roof_eave_x, y, roof_eave_z),
            ],
            n,
            [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
        );
    }

    // Small cottage hearth chimney rising on the leeward west slope
    b.push_aabb(
        Vec3::new(-0.56, 0.16, 0.25),
        Vec3::new(-0.26, 0.46, 0.98),
        0.8,
    );
}

/// 6: Ornate circular Oathgate plaza plinth + concentric raised ring + cardinal alignment pylons.
fn build_oathgate_ring(b: &mut SolidBuilder) {
    const SEG: u32 = 24;
    // Broad stepped circular outer plinth
    b.push_frustum(-1.00, -0.35, 1.00, 0.96, SEG, true, true, 3.0);
    // Second recessed terrace step
    b.push_frustum(-0.35, 0.12, 0.86, 0.84, SEG, false, true, 3.0);

    // Concentric raised Oathgate bronze/stone ring wall (`r in [0.58, 0.78]`, `z in [0.12, 0.68]`)
    b.push_frustum(0.12, 0.68, 0.78, 0.75, SEG, false, false, 3.0);
    b.push_inner_cylinder(0.12, 0.68, 0.58, SEG, 2.0);
    b.push_annulus(0.68, 0.58, 0.75, SEG, true);

    // Central raised Oathgate keyhole dais inside the sunken ring
    b.push_frustum(0.12, 0.48, 0.26, 0.22, 12, false, true, 1.0);
    b.push_frustum(0.48, 0.62, 0.14, 0.10, 12, false, true, 1.0);

    // 4 cardinal alignment pylons around the Oathgate ring rim (`+X, -X, +Y, -Y`)
    for i in 0..4 {
        let ang = i as f32 * FRAC_PI_2;
        let (s, c) = ang.sin_cos();
        let cx = c * 0.68;
        let cy = s * 0.68;
        let (hx, hy) = if i % 2 == 0 {
            (0.14, 0.09)
        } else {
            (0.09, 0.14)
        };
        b.push_aabb(
            Vec3::new(cx - hx, cy - hy, 0.12),
            Vec3::new(cx + hx, cy + hy, 1.00),
            0.8,
        );
    }
}

/// 7: Monumental Urithiru-style terraced bastion with battered base,
/// recessed gallery arcade, projecting buttress piers, and upper stepped crown.
fn build_stepped_tier(b: &mut SolidBuilder) {
    // 1. Heavy battered lower plinth (`z in [-1.0, -0.22]`, tapering from 1.00 to 0.92)
    push_tapered_prism(b, -1.00, -0.22, 1.00, 0.92);

    // 2. Recessed central gallery core (`z in [-0.22, 0.48]`, half-width 0.78)
    b.push_aabb(
        Vec3::new(-0.78, -0.78, -0.22),
        Vec3::new(0.78, 0.78, 0.48),
        1.0,
    );

    // 3. 8 monumental vertical buttress piers (4 corners + 4 mid-wall) creating deep shadow arcades
    let piers: [(f32, f32, f32, f32); 8] = [
        // Corner bastions
        (-0.94, -0.94, 0.16, 0.16),
        (0.94, -0.94, 0.16, 0.16),
        (0.94, 0.94, 0.16, 0.16),
        (-0.94, 0.94, 0.16, 0.16),
        // Mid-wall piers
        (0.0, -0.90, 0.14, 0.12),
        (0.0, 0.90, 0.14, 0.12),
        (-0.90, 0.0, 0.12, 0.14),
        (0.90, 0.0, 0.12, 0.14),
    ];
    for (cx, cy, hx, hy) in piers {
        let min = Vec3::new((cx - hx).max(-0.98), (cy - hy).max(-0.98), -0.24);
        let max = Vec3::new((cx + hx).min(0.98), (cy + hy).min(0.98), 0.56);
        b.push_aabb(min, max, 0.75);
    }

    // 4. Upper stepped cornice ledge (`z in [0.48, 0.64]`)
    b.push_aabb(
        Vec3::new(-0.92, -0.92, 0.48),
        Vec3::new(0.92, 0.92, 0.64),
        1.0,
    );

    // 5. Tapered upper bastion terrace crown (`z in [0.64, 1.00]`, 0.86 -> 0.76)
    push_tapered_prism(b, 0.64, 1.00, 0.86, 0.76);
}

/// Square truncated pyramid (battered stone wall tier) along Z.
fn push_tapered_prism(b: &mut SolidBuilder, z0: f32, z1: f32, h0: f32, h1: f32) {
    let corners0 = [
        Vec3::new(-h0, -h0, z0),
        Vec3::new(h0, -h0, z0),
        Vec3::new(h0, h0, z0),
        Vec3::new(-h0, h0, z0),
    ];
    let corners1 = [
        Vec3::new(-h1, -h1, z1),
        Vec3::new(h1, -h1, z1),
        Vec3::new(h1, h1, z1),
        Vec3::new(-h1, h1, z1),
    ];
    let dz = z1 - z0;
    let dh = h0 - h1;
    let side_normals = [
        Vec3::new(0.0, -dz, dh).normalize(),
        Vec3::new(dz, 0.0, dh).normalize(),
        Vec3::new(0.0, dz, dh).normalize(),
        Vec3::new(-dz, 0.0, dh).normalize(),
    ];
    for i in 0..4 {
        let j = (i + 1) % 4;
        b.push_quad(
            [corners0[i], corners0[j], corners1[j], corners1[i]],
            side_normals[i],
            [
                Vec2::new(0.0, 1.0),
                Vec2::new(1.0, 1.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 0.0),
            ],
        );
    }
    // Top cap (+Z)
    b.push_quad(corners1, Vec3::Z, [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]);
    // Bottom cap (-Z)
    b.push_quad(
        [corners0[3], corners0[2], corners0[1], corners0[0]],
        Vec3::NEG_Z,
        [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
    );
}

fn triplanar_uv(p: Vec3, n: Vec3) -> Vec2 {
    let an = n.abs();
    if an.z >= an.x && an.z >= an.y {
        Vec2::new(p.x * 0.5 + 0.5, p.y * 0.5 + 0.5)
    } else if an.x >= an.y {
        Vec2::new(p.y * 0.5 + 0.5, 0.5 - p.z * 0.5)
    } else {
        Vec2::new(p.x * 0.5 + 0.5, 0.5 - p.z * 0.5)
    }
}

fn hash3(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b9)
        ^ (y as u32).wrapping_mul(0x85eb_ca6b)
        ^ (z as u32).wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

fn noise3d(p: Vec3) -> f32 {
    let ix = p.x.floor() as i32;
    let iy = p.y.floor() as i32;
    let iz = p.z.floor() as i32;
    let fx = p.x - ix as f32;
    let fy = p.y - iy as f32;
    let fz = p.z - iz as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let sz = fz * fz * (3.0 - 2.0 * fz);

    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let c000 = hash3(ix, iy, iz);
    let c100 = hash3(ix + 1, iy, iz);
    let c010 = hash3(ix, iy + 1, iz);
    let c110 = hash3(ix + 1, iy + 1, iz);
    let c001 = hash3(ix, iy, iz + 1);
    let c101 = hash3(ix + 1, iy, iz + 1);
    let c011 = hash3(ix, iy + 1, iz + 1);
    let c111 = hash3(ix + 1, iy + 1, iz + 1);

    let x00 = lerp(c000, c100, sx);
    let x10 = lerp(c010, c110, sx);
    let x01 = lerp(c001, c101, sx);
    let x11 = lerp(c011, c111, sx);
    let y0 = lerp(x00, x10, sy);
    let y1 = lerp(x01, x11, sy);
    lerp(y0, y1, sz)
}

/// 8: Stretch of a rock fin along X with open joints: neighbours continue its profile.
fn build_fin(b: &mut SolidBuilder) {
    const ROWS: usize = 10;
    // Both flanks of the cross-section at height `t`.
    let flank = |t: f32| {
        let (half, lean) = (0.06 + 0.94 * (1.0 - t).powf(0.8), 0.55 * t * t);
        (lean - half, lean + half)
    };
    for row in 0..ROWS {
        let (t0, t1) = (row as f32 / ROWS as f32, (row + 1) as f32 / ROWS as f32);
        let (z0, z1) = (t0 * 2.0 - 1.0, t1 * 2.0 - 1.0);
        let ((s0, n0), (s1, n1)) = (flank(t0), flank(t1));
        for (y0, y1, side) in [(s0, s1, -1.0), (n0, n1, 1.0)] {
            b.push_quad(
                [
                    Vec3::new(-1.0, y0, z0),
                    Vec3::new(1.0, y0, z0),
                    Vec3::new(1.0, y1, z1),
                    Vec3::new(-1.0, y1, z1),
                ],
                Vec3::new(0.0, z1 - z0, y0 - y1) * side,
                [
                    Vec2::new(0.0, 1.0 - t0),
                    Vec2::new(1.0, 1.0 - t0),
                    Vec2::new(1.0, 1.0 - t1),
                    Vec2::new(0.0, 1.0 - t1),
                ],
            );
        }
        for x in [-1.0, 1.0] {
            b.push_quad(
                [
                    Vec3::new(x, s0, z0),
                    Vec3::new(x, n0, z0),
                    Vec3::new(x, n1, z1),
                    Vec3::new(x, s1, z1),
                ],
                Vec3::X * x,
                [
                    Vec2::new(0.0, 1.0 - t0),
                    Vec2::new(1.0, 1.0 - t0),
                    Vec2::new(1.0, 1.0 - t1),
                    Vec2::new(0.0, 1.0 - t1),
                ],
            );
        }
    }
    let (s, n) = flank(1.0);
    b.push_quad(
        [
            Vec3::new(-1.0, s, 1.0),
            Vec3::new(1.0, s, 1.0),
            Vec3::new(1.0, n, 1.0),
            Vec3::new(-1.0, n, 1.0),
        ],
        Vec3::Z,
        [
            Vec2::ZERO,
            Vec2::X,
            Vec2::new(1.0, 0.1),
            Vec2::new(0.0, 0.1),
        ],
    );
}

/// 12: Hull of a ship, bow towards +X: full amidships, with a raked bow and a high stern.
fn build_hull(b: &mut SolidBuilder) {
    const STATIONS: usize = 14;
    const RIBS: usize = 5;
    let deck = |x: f32| -0.05 + if x < -0.55 { 0.55 } else { 0.0 } + 0.45 * x.max(0.0).powi(3);
    // Rail, side and keel at station `x`, from top to bottom.
    let rib = |x: f32| -> [Vec3; RIBS] {
        let bow = (1.0 - x.max(0.0).powf(2.6)).max(0.0);
        let stern = 1.0 - 0.45 * (-x).max(0.0).powi(4);
        let full = bow.sqrt() * stern;
        let top = 0.30 + 0.70 * x.abs().powf(2.2);
        let keel = -1.0 + 0.55 * x.max(0.0).powi(5) + 0.20 * (-x).max(0.0).powi(4);
        [
            (1.0, 1.0),
            (0.98, 0.55),
            (0.90, 0.18),
            (0.55, -0.35),
            (0.04, -1.0),
        ]
        .map(|(w, h)| {
            let z = if h >= 0.0 { h * top } else { -h * keel };
            // The bow leans forward above the water.
            let rake = 0.10 * x.max(0.0).powi(3) * (z - top);
            Vec3::new(
                x + rake,
                w * if x < 0.999 { full.max(0.03) } else { 0.0 },
                z,
            )
        })
    };
    let at = |i: usize| -1.0 + 2.0 * i as f32 / STATIONS as f32;
    for i in 0..STATIONS {
        let (r0, r1) = (rib(at(i)), rib(at(i + 1)));
        let (u0, u1) = (i as f32 * 0.5, (i + 1) as f32 * 0.5);
        for side in [-1.0_f32, 1.0] {
            let turn = Vec3::new(1.0, side, 1.0);
            for k in 0..RIBS - 1 {
                let q = [r0[k + 1], r1[k + 1], r1[k], r0[k]].map(|p| p * turn);
                let normal = (q[1] - q[0]).cross(q[3] - q[0]);
                let out = Vec3::new(0.0, side, 0.0);
                let (v0, v1) = (k as f32 * 0.4, (k + 1) as f32 * 0.4);
                b.push_quad(
                    q,
                    if normal.dot(out) < 0.0 {
                        -normal
                    } else {
                        normal
                    },
                    [
                        Vec2::new(u0, v1),
                        Vec2::new(u1, v1),
                        Vec2::new(u1, v0),
                        Vec2::new(u0, v0),
                    ],
                );
            }
            // Inside of the rail.
            let (d0, d1) = (deck(at(i)), deck(at(i + 1)));
            let inner = |p: Vec3, z: f32| Vec3::new(p.x, p.y * side * 0.96, z);
            b.push_quad(
                [
                    inner(r0[0], d0),
                    inner(r1[0], d1),
                    inner(r1[0], r1[0].z),
                    inner(r0[0], r0[0].z),
                ],
                Vec3::new(0.0, -side, 0.0),
                [
                    Vec2::new(u0, 0.4),
                    Vec2::new(u1, 0.4),
                    Vec2::new(u1, 0.0),
                    Vec2::new(u0, 0.0),
                ],
            );
        }
        let (d0, d1) = (deck(at(i)), deck(at(i + 1)));
        b.push_quad(
            [
                Vec3::new(r0[0].x, -r0[0].y, d0),
                Vec3::new(r1[0].x, -r1[0].y, d1),
                Vec3::new(r1[0].x, r1[0].y, d1),
                Vec3::new(r0[0].x, r0[0].y, d0),
            ],
            Vec3::Z,
            [
                Vec2::new(u0, 0.0),
                Vec2::new(u1, 0.0),
                Vec2::new(u1, 1.0),
                Vec2::new(u0, 1.0),
            ],
        );
    }
    // The flat stern.
    let r = rib(-1.0);
    for k in 0..RIBS - 1 {
        let (a, c) = (r[k], r[k + 1]);
        let turned = |p: Vec3| p * Vec3::new(1.0, -1.0, 1.0);
        b.push_quad(
            [turned(c), c, a, turned(a)],
            Vec3::NEG_X,
            [Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO],
        );
    }
}

/// 13: A square sail hanging from its yard, bulging towards +X. Seen from both sides.
fn build_sail(b: &mut SolidBuilder) {
    const N: usize = 6;
    let at = |i: usize, k: usize| {
        let (u, v) = (i as f32 / N as f32, k as f32 / N as f32);
        let y = (u * 2.0 - 1.0) * (0.86 + 0.14 * (1.0 - v));
        let belly = (1.0 - (u * 2.0 - 1.0).powi(2)) * (v * 2.6).min(1.0) * (1.0 - 0.35 * v);
        Vec3::new(-1.0 + 2.0 * belly, y, 1.0 - 2.0 * v)
    };
    for (i, k) in (0..N).flat_map(|i| (0..N).map(move |k| (i, k))) {
        let q = [at(i, k + 1), at(i + 1, k + 1), at(i + 1, k), at(i, k)];
        let normal = (q[1] - q[0]).cross(q[3] - q[0]);
        let uv = |i: usize, k: usize| Vec2::new(i as f32, k as f32) / N as f32;
        let uvs = [uv(i, k + 1), uv(i + 1, k + 1), uv(i + 1, k), uv(i, k)];
        b.push_quad(q, normal, uvs);
        b.push_quad(q, -normal, uvs);
    }
}

/// 14: Block with a round arch cut out of its underside.
fn build_arch(b: &mut SolidBuilder) {
    const N: usize = 12;
    /// Of the opening, as a share of the width.
    const R: f32 = 0.84;
    let uv = |p: Vec3| Vec2::new(p.x * 0.5 + 0.5, 0.25 - p.z * 0.25);
    let curve = |i: usize, y: f32| {
        let (s, c) = (i as f32 / N as f32 * PI).sin_cos();
        Vec3::new(-c * R, y, -1.0 + s * R * 2.0)
    };
    // The outline above, one point for each of the curve.
    let outline = |i: usize, y: f32| {
        let q = curve(i, y);
        let d = Vec2::new(q.x, (q.z + 1.0) * 0.5);
        let grow = (1.0 / d.x.abs().max(1e-4)).min(1.0 / d.y.max(1e-4));
        Vec3::new(d.x * grow, y, (d.y * grow) * 2.0 - 1.0)
    };
    for i in 0..N {
        for y in [-1.0f32, 1.0] {
            let q = [
                curve(i, y),
                curve(i + 1, y),
                outline(i + 1, y),
                outline(i, y),
            ];
            b.push_quad(q, Vec3::Y * y, q.map(uv));
        }
        let q = [
            curve(i, -1.0),
            curve(i + 1, -1.0),
            curve(i + 1, 1.0),
            curve(i, 1.0),
        ];
        let mid = (q[0] + q[1]) * 0.5;
        let along = |i: usize| i as f32 / N as f32;
        let uvs = [(i, 0.0), (i + 1, 0.0), (i + 1, 0.2), (i, 0.2)];
        b.push_quad(
            q,
            Vec3::new(-mid.x, 0.0, -(mid.z + 1.0) * 0.5),
            uvs.map(|(i, v)| Vec2::new(along(i), v)),
        );
    }
    let (lo, hi) = (Vec3::splat(-1.0), Vec3::splat(1.0));
    let top = [(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)];
    b.push_quad(
        top.map(|(x, y)| Vec3::new(x, y, 1.0)),
        Vec3::Z,
        top.map(|(x, y)| Vec2::new(x * 0.5, y * 0.1)),
    );
    for x in [-1.0f32, 1.0] {
        let side = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        b.push_quad(
            side.map(|(y, z)| Vec3::new(x, y, z)),
            Vec3::X * x,
            side.map(|(y, z)| Vec2::new(y * 0.1, -z * 0.25)),
        );
    }
}

/// 15: Quarter of a cylinder around the edge at (+1, -1).
fn build_quarter(b: &mut SolidBuilder) {
    const N: usize = 24;
    let corner = Vec2::new(1.0, -1.0);
    let rim = |i: usize| {
        let (s, c) = (i as f32 / N as f32 * FRAC_PI_2).sin_cos();
        Vec2::new(-c, s)
    };
    let up = |p: Vec2, z: f32| p.extend(z);
    for i in 0..N {
        let (m, n) = (rim(i), rim(i + 1));
        let (p, q) = (corner + m * 2.0, corner + n * 2.0);
        let v = |i: usize| i as f32 / N as f32 * 1.6;
        b.push_smooth_quad(
            [up(p, -1.0), up(q, -1.0), up(q, 1.0), up(p, 1.0)],
            [m, n, n, m].map(|n| n.extend(0.0)),
            [
                Vec2::new(v(i), 1.0),
                Vec2::new(v(i + 1), 1.0),
                Vec2::new(v(i + 1), 0.0),
                Vec2::new(v(i), 0.0),
            ],
        );
        for z in [-1.0f32, 1.0] {
            b.push_tri(
                up(corner, z),
                up(p, z),
                up(q, z),
                Vec3::Z * z,
                [corner, p, q].map(|p| p * 0.5 + 0.5),
            );
        }
    }
    let uvs = [Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO];
    for (far, normal) in [
        (Vec2::new(-1.0, -1.0), Vec3::NEG_Y),
        (Vec2::new(1.0, 1.0), Vec3::X),
    ] {
        b.push_quad(
            [
                up(far, -1.0),
                up(corner, -1.0),
                up(corner, 1.0),
                up(far, 1.0),
            ],
            normal,
            uvs,
        );
    }
}

/// 16: Front, sides, top and bottom of a box. Only its outer faces are drawn, so from behind it is
/// not there.
fn build_pane(b: &mut SolidBuilder) {
    let uvs = [Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO];
    let (l, r) = (-1.0f32, 1.0f32);
    let p = Vec3::new;
    for (q, n) in [
        (
            [p(l, l, l), p(r, l, l), p(r, l, r), p(l, l, r)],
            Vec3::NEG_Y,
        ),
        (
            [p(l, r, l), p(l, l, l), p(l, l, r), p(l, r, r)],
            Vec3::NEG_X,
        ),
        ([p(r, l, l), p(r, r, l), p(r, r, r), p(r, l, r)], Vec3::X),
        ([p(l, l, r), p(r, l, r), p(r, r, r), p(l, r, r)], Vec3::Z),
        (
            [p(l, r, l), p(r, r, l), p(r, l, l), p(l, l, l)],
            Vec3::NEG_Z,
        ),
    ] {
        b.push_quad(q, n, uvs);
    }
}

/// Height and radius from foot to tip.
const BULB: [(f32, f32); 15] = [
    (-1.0, 0.86),
    (-0.88, 0.93),
    (-0.74, 0.98),
    (-0.58, 1.0),
    (-0.42, 0.985),
    (-0.26, 0.94),
    (-0.10, 0.86),
    (0.06, 0.745),
    (0.20, 0.60),
    (0.33, 0.435),
    (0.44, 0.285),
    (0.55, 0.165),
    (0.68, 0.08),
    (0.84, 0.032),
    (1.0, 0.0),
];
const CUPOLA: [(f32, f32); 13] = [
    (-1.0, 1.0),
    (-0.74, 0.9914),
    (-0.4824, 0.9659),
    (-0.2346, 0.9239),
    (0.0, 0.866),
    (0.2176, 0.7934),
    (0.4142, 0.707),
    (0.5867, 0.6088),
    (0.7321, 0.5),
    (0.8478, 0.3827),
    (0.9319, 0.2588),
    (0.9829, 0.1305),
    (1.0, 0.0),
];

/// 18 and 19: Domes with raised ribs.
fn build_turned(b: &mut SolidBuilder, profile: &[(f32, f32)], ribs: f32, deep: f32) {
    const SEG: usize = 96;
    let at = |i: usize, ring: usize| {
        let a = i as f32 / SEG as f32 * TAU;
        // Narrow ridges with wide fields between them.
        let ridge = (a * ribs).cos().max(0.0).powi(6);
        let r = profile[ring].1 * (1.0 + deep * (ridge * 2.0 - 1.0));
        Vec3::new(a.cos() * r, a.sin() * r, profile[ring].0)
    };
    let normal = |i: usize, ring: usize| {
        let round = at((i + 1) % SEG, ring) - at((i + SEG - 1) % SEG, ring);
        let up = at(i % SEG, (ring + 1).min(profile.len() - 1)) - at(i % SEG, ring.max(1) - 1);
        if ring + 1 == profile.len() {
            Vec3::Z
        } else {
            round.cross(up).normalize_or(Vec3::Z)
        }
    };
    let last = (profile.len() - 1) as f32;
    for ring in 0..profile.len() - 1 {
        for i in 0..SEG {
            let q = [(i, ring), (i + 1, ring), (i + 1, ring + 1), (i, ring + 1)];
            b.push_smooth_quad(
                q.map(|(i, r)| at(i % SEG, r)),
                q.map(|(i, r)| normal(i % SEG, r)),
                q.map(|(i, r)| Vec2::new(i as f32 / SEG as f32 * 4.0, 1.0 - r as f32 / last)),
            );
        }
    }
}

/// 17: Handrail on posts, with a kerb below.
fn build_balustrade(b: &mut SolidBuilder) {
    b.push_aabb(Vec3::new(-1.0, -1.0, 0.72), Vec3::ONE, 0.5);
    b.push_aabb(Vec3::new(-1.0, -0.8, -1.0), Vec3::new(1.0, 0.8, -0.78), 0.5);
    for i in 0..12 {
        let x = (i as f32 + 0.5) / 6.0 - 1.0;
        let half = Vec3::new(0.026, 0.55, 0.75);
        let c = Vec3::new(x, 0.0, -0.03);
        b.push_aabb(c - half, c + half, 0.4);
    }
}

/// 9, 10: Pitched roof with its ridge along X, reaching out to `ridge`: 1 gives gables, less hips.
fn build_pitched_roof(b: &mut SolidBuilder, ridge: f32) {
    let foot = |x: f32, y: f32| Vec3::new(x, y, -1.0);
    let top = |x: f32| Vec3::new(x * ridge, 0.0, 1.0);
    for y in [-1.0_f32, 1.0] {
        b.push_quad(
            [foot(-1.0, y), foot(1.0, y), top(1.0), top(-1.0)],
            Vec3::new(0.0, 2.0 * y, 1.0),
            [
                Vec2::new(0.0, 1.0),
                Vec2::new(2.0, 1.0),
                Vec2::new(1.0 + ridge, 0.0),
                Vec2::new(1.0 - ridge, 0.0),
            ],
        );
    }
    for x in [-1.0_f32, 1.0] {
        b.push_tri(
            foot(x, -1.0),
            foot(x, 1.0),
            top(x),
            Vec3::new(2.0 * x, 0.0, 1.0 - ridge),
            [
                Vec2::new(0.0, 1.0),
                Vec2::new(2.0, 1.0),
                Vec2::new(1.0, 0.0),
            ],
        );
    }
    b.push_quad(
        [
            foot(-1.0, -1.0),
            foot(1.0, -1.0),
            foot(1.0, 1.0),
            foot(-1.0, 1.0),
        ],
        Vec3::NEG_Z,
        [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
    );
}

/// 11: Parapets with merlons along both edges of a wall walk.
fn build_battlement(b: &mut SolidBuilder) {
    const MERLONS: usize = 6;
    for (y0, y1) in [(-1.0, -0.78), (0.78, 1.0)] {
        b.push_aabb(Vec3::new(-1.0, y0, -1.0), Vec3::new(1.0, y1, 0.0), 1.0);
        for i in 0..MERLONS {
            let x = -1.0 + 2.0 * (i as f32 + 0.22) / MERLONS as f32;
            let len = 2.0 * 0.56 / MERLONS as f32;
            b.push_aabb(Vec3::new(x, y0, 0.0), Vec3::new(x + len, y1, 1.0), 1.0);
        }
    }
}
