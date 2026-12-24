//! Falling water: the falls of the rivers, fitted to the finished ground, and the hand-placed
//! streams of spots. Everything else about a river is part of the terrain; only a free-falling
//! sheet needs a surface of its own.

use glam::{DVec2, DVec3, Vec2, Vec3};
use rayon::prelude::*;
use roshar_pack::{Stream, WorldPack};

use crate::base_terrain::RiverFall;
use crate::geology::geo_sample;
use crate::land::land;
use crate::rall_ground;
use crate::sample_height;
use crate::valley;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallVert {
    /// Relative to the anchor of the waterfall.
    pub pos: Vec3,
    /// Metres from the middle of the stream.
    pub across: f32,
    /// Seconds the water has been under way, so that a pattern moving with it speeds up as it falls.
    pub age: f32,
    /// `0` smooth water .. `1` broken up into foam.
    pub foam: f32,
    pub alpha: f32,
}

/// A grid of vertices, `cols` wide, from the source down.
#[derive(Clone, Debug)]
pub struct Waterfall {
    pub anchor: DVec3,
    pub cols: usize,
    pub verts: Vec<FallVert>,
    /// Spray at the foot: place relative to the anchor and radius.
    pub mist: Vec<(Vec3, f32)>,
    /// From the first vertex to the last, metres.
    pub drop_m: f32,
    /// Everything lies within this distance of the anchor.
    pub reach_m: f32,
}

const GRAVITY: f32 = 9.81;

/// All waterfalls of the world, in a fixed order.
pub fn waterfalls(world: &WorldPack) -> Vec<Waterfall> {
    let rivers = land(world).base().map_or(Vec::new(), |b| b.river_falls());
    let mut out: Vec<Waterfall> = rivers
        .par_iter()
        .filter_map(|f| river_fall(world, f))
        .collect();
    if world.cities.iter().any(|c| c.center == rall_ground::CENTER) {
        out.extend(rall_ground::falls().map(|s| stream(world, rall_ground::CENTER, &s)));
    }
    if world.nations.len() >= 10 {
        let (source, points) = valley::fall(|p| sample_height(world, p));
        out.push(stream(world, source, &Stream { points }));
    }
    for sp in &world.spots {
        out.extend(sp.streams.iter().map(|s| stream(world, sp.center, s)));
    }
    out
}

fn finish(anchor: DVec3, cols: usize, verts: Vec<FallVert>, mist: Vec<(Vec3, f32)>) -> Waterfall {
    let z = |v: &FallVert| v.pos.z;
    let hi = verts.iter().map(z).fold(f32::MIN, f32::max);
    let lo = verts.iter().map(z).fold(f32::MAX, f32::min);
    Waterfall {
        anchor,
        cols,
        reach_m: (verts.iter().map(|v| v.pos.length()))
            .chain(mist.iter().map(|m| m.0.length() + m.1))
            .fold(0.0, f32::max),
        verts,
        mist,
        drop_m: hi - lo,
    }
}

/// Fit a sheet of water to a fall: find the lip of the finished ground across the river, then let
/// the water fall, following the rock wherever that stands in the way.
fn river_fall(world: &WorldPack, f: &RiverFall) -> Option<Waterfall> {
    const COLS: usize = 33;
    const ROWS: usize = 18;
    let side = f.on.perp();
    let at = |u: f64, s: f64| f.pos + side * u + f.on * s;
    // Lip of every column that carries water over the edge.
    let lips: Vec<Option<(f64, f64)>> = (0..COLS)
        .map(|c| {
            let u = (c as f64 / (COLS - 1) as f64 - 0.5) * 1.06 * f.width as f64;
            let wet = |s: f64| {
                let g = geo_sample(world, at(u, s));
                g.is_water && g.height > f.level - 2.5
            };
            let (from, to) = (-1.4 * f.width as f64, 0.8 * f.width as f64);
            if !wet(from) {
                return None;
            }
            let mut s = from;
            while wet(s + 3.0) {
                s += 3.0;
                if s > to {
                    return None;
                }
            }
            let (mut lo, mut hi) = (s, s + 3.0);
            for _ in 0..5 {
                let m = 0.5 * (lo + hi);
                if wet(m) { lo = m } else { hi = m }
            }
            // The far bank of a bend is no lip.
            (sample_height(world, at(u, lo + 9.0)) < f.level - 4.0).then_some((u, lo))
        })
        .collect();
    let runs = lips.split(|l| l.is_none());
    let mut lips: Vec<(f64, f64)> = runs
        .max_by_key(|r| r.len())?
        .iter()
        .flatten()
        .copied()
        .collect();
    let cols = lips.len();
    if cols < 6 {
        return None;
    }
    let raw = lips.clone();
    for c in 1..cols - 1 {
        lips[c].1 = 0.25 * (raw[c - 1].1 + raw[c + 1].1) + 0.5 * raw[c].1;
    }

    let anchor = f.pos.extend(f.level as f64);
    let rel = |p: DVec2, z: f32| (p - f.pos).as_vec2().extend(z - f.level);
    let mut columns: Vec<Vec<(Vec3, f32)>> = Vec::with_capacity(cols);
    for c in 0..cols {
        let (a, b) = (lips[c.saturating_sub(2)], lips[(c + 2).min(cols - 1)]);
        // Water leaves the edge square to it more than along the river.
        let edge = (at(b.0, b.1) - at(a.0, a.1)).normalize_or(side);
        let out = (f.on * 0.6 - edge.perp()).normalize_or(f.on);
        let out = if out.dot(f.on) < 0.0 { f.on } else { out };
        columns.push(descend(world, at(lips[c].0, lips[c].1), f.level, out, rel));
    }

    let mut verts = Vec::with_capacity((ROWS + 2) * cols);
    let middle = 0.5 * (lips[0].0 + lips[cols - 1].0);
    let across = |c: usize| (lips[c].0 - middle) as f32;
    let rim = |c: usize| ((c.min(cols - 1 - c)) as f32 / 1.5).min(1.0);
    // Fade in on the river above the lip.
    for (c, lip) in lips.iter().enumerate() {
        verts.push(FallVert {
            pos: rel(at(lip.0, lip.1 - 5.0), f.level + 0.12),
            across: across(c),
            age: -1.2,
            foam: 0.0,
            alpha: 0.0,
        });
    }
    for row in 0..ROWS {
        let t = row as f32 / (ROWS - 1) as f32;
        for (c, path) in columns.iter().enumerate() {
            let x = t * (path.len() - 1) as f32;
            let k = (x as usize).min(path.len() - 2);
            let (a, b) = (path[k], path[k + 1]);
            let age = a.1 + (b.1 - a.1) * (x - k as f32);
            verts.push(FallVert {
                pos: a.0.lerp(b.0, x - k as f32),
                across: across(c),
                age,
                foam: (0.25 + age * 0.75).min(1.0),
                alpha: rim(c),
            });
        }
    }
    // Run out over the plunge pool.
    for (c, path) in columns.iter().enumerate() {
        let (a, b) = (path[path.len() - 2].0, path[path.len() - 1]);
        let on = (b.0 - a).truncate().normalize_or(f.on.as_vec2());
        verts.push(FallVert {
            pos: b.0 + (on * 7.0).extend(0.0),
            across: across(c),
            age: b.1 + 1.0,
            foam: 1.0,
            alpha: 0.0,
        });
    }
    let drop = |p: &[(Vec3, f32)]| -p[p.len() - 1].0.z;
    let mist = (columns.iter().step_by(3))
        .map(|p| (p[p.len() - 1].0, 5.0 + 0.22 * drop(p)))
        .collect();
    let w = finish(anchor, cols, verts, mist);
    (w.drop_m > 5.0).then_some(w)
}

/// Path of the water from the lip at `p` to the foot of the fall: positions and time.
fn descend(
    world: &WorldPack,
    p: DVec2,
    level: f32,
    out: DVec2,
    rel: impl Fn(DVec2, f32) -> Vec3,
) -> Vec<(Vec3, f32)> {
    const DT: f32 = 0.08;
    const SPEED: f32 = 4.2;
    let mut path = vec![(rel(p, level + 0.1), 0.0)];
    let (mut z, mut vz) = (level + 0.1, 0.0f32);
    for k in 1..150 {
        let t = k as f32 * DT;
        let q = p + out * (SPEED * t) as f64;
        let ground = sample_height(world, q) + 0.35;
        vz -= GRAVITY * DT;
        let free = z + vz * DT;
        let next = free.max(ground);
        if next > free {
            // Dragged along the rock.
            vz = ((next - z) / DT).min(0.0);
        }
        z = next.min(z);
        path.push((rel(q, z), t));
        let ahead = sample_height(world, q + out * 4.0) + 0.35;
        if z <= ground + 0.01 && ahead > ground - 1.6 && z < level - 4.0 {
            break;
        }
    }
    path
}

fn stream(world: &WorldPack, centre: DVec2, s: &Stream) -> Waterfall {
    const COLS: usize = 5;
    let ground = sample_height(world, centre + s.points[0].truncate().truncate().as_dvec2());
    let anchor = centre.extend(ground as f64);
    let mut verts = Vec::new();
    let mut age = 0.0;
    let mut on = Vec2::ZERO;
    let mut push = |p: glam::Vec4, on: Vec2, age: f32, foam: f32| {
        for c in 0..COLS {
            let u = (c as f32 / (COLS - 1) as f32 - 0.5) * p.w;
            verts.push(FallVert {
                pos: p.truncate() + (on.perp() * u).extend(0.0),
                across: u,
                age,
                foam,
                alpha: 1.0,
            });
        }
    };
    let falls = |a: glam::Vec4, b: glam::Vec4| {
        let d = b - a;
        d.z < -1.5 * d.truncate().truncate().length()
    };
    let mut mist = Vec::new();
    for w in s.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let d = (b - a).truncate();
        if d.truncate().length() > 0.05 {
            on = d.truncate().normalize();
        }
        let fall = falls(a, b);
        let steps = (d.length() / 1.5).ceil().max(1.0) as usize;
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            if fall {
                // Out at an even speed, and faster and faster down.
                let mut p = a.lerp(b, t);
                p.z = a.z + d.z * t * t;
                let foam = 0.3 + 0.7 * (-d.z * t * t / 22.0).max(t).min(1.0);
                push(p, on, age + (2.0 * -d.z / GRAVITY).sqrt() * t, foam);
            } else {
                push(a.lerp(b, t), on, age + d.length() * t / 1.6, 0.0);
            }
        }
        age += if fall {
            (2.0 * -d.z / GRAVITY).sqrt()
        } else {
            d.length() / 1.6
        };
        if fall && d.z < -4.0 {
            for x in [-0.4, 0.0, 0.4] {
                let at = b.truncate() + (on.perp() * b.w * x).extend(0.0);
                mist.push((at, (0.8 + 0.12 * -d.z).min(16.0)));
            }
        }
    }
    finish(anchor, COLS, verts, mist)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec4;

    #[test]
    fn hand_placed_streams_run_from_source_to_foot() {
        let world = crate::tests::synthetic_world();
        let s = Stream {
            points: vec![
                Vec4::new(0.0, 0.0, 30.0, 6.0),
                Vec4::new(0.0, -12.0, 30.0, 6.0),
                Vec4::new(0.0, -13.0, 10.0, 6.0),
            ],
        };
        let w = stream(&world, DVec2::new(4.0e6, 1.7e6), &s);
        assert_eq!(w.verts.len() % w.cols, 0);
        assert!((w.drop_m - 20.0).abs() < 1e-3 && !w.mist.is_empty());
        for (a, b) in w.verts.iter().zip(&w.verts[w.cols..]) {
            assert!(b.age >= a.age && b.pos.z <= a.pos.z);
            assert!(a.pos.length() <= w.reach_m);
        }
    }
}
