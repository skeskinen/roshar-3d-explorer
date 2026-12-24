//! The Valley, home of the Nightwatcher: a hollow in the mountains with cliffs all around, so full of plants that it
//! looks impassable. A gorge winds in from the north; a trail and a creek share it. Shape and size are ours.

use std::sync::OnceLock;

use glam::{DVec2, DVec3, Quat, Vec2, Vec3};
use roshar_pack::{Ground, Material, Shape, Solid};

use crate::chasm_floor::{put, unit, vine};
use crate::geology::EmitArea;
use crate::noise::{grad_noise2, hash2, smoothstep};

/// In the middle of the hollow.
pub(crate) const CENTER: DVec2 = DVec2::new(2_347_008.0, 1_105_920.0);
pub(crate) const FLOOR_Z: f32 = 1_236.0;
/// Half the size of the hollow from west to east, and how much longer it is from south to north.
const HALF_M: f32 = 1_150.0;
const LONG: f32 = 1.25;
/// Width of the cliffs around it, and of those along the gorge.
const CLIFF_M: f32 = 230.0;
const GORGE_CLIFF_M: f32 = 80.0;
/// Where the gorge begins and where the mountains end, north of the middle.
const GORGE_M: f32 = 900.0;
const END_M: f32 = 4_300.0;
/// The clearing where the trail ends.
const CLEARING_M: f32 = 34.0;

fn noise(seed: u64, p: Vec2, size: f64) -> f32 {
    grad_noise2(0x7A11_E700 + seed, p.as_dvec2() / size)
}

/// How far east the way in lies at `y`.
fn course(y: f32) -> f32 {
    70.0 * (y / 260.0).sin() + 30.0 * (y / 97.0 + 1.0).sin()
}

/// Distance to the foot of the cliffs from inside the hollow, negative outside.
fn hollow(p: Vec2) -> f32 {
    let q = p
        + Vec2::new(noise(1, p, 900.0), noise(2, p, 900.0)) * 260.0
        + Vec2::new(noise(3, p, 230.0), noise(4, p, 230.0)) * 30.0;
    HALF_M - q.x.hypot(q.y / LONG)
}

/// The same for the floor of the gorge.
fn gorge(p: Vec2) -> f32 {
    if p.y < GORGE_M {
        return -1e6;
    }
    let half = 15.0 + 5.0 * noise(5, Vec2::new(0.0, p.y), 130.0) + 4.0 * noise(6, p, 40.0);
    // Opens like a mouth at the end.
    half + 60.0 * smoothstep(3_300.0, END_M, p.y) - (p.x - course(p.y)).abs()
}

/// From 0 at the foot of a cliff to 1 at its brink, with a ledge on the way.
fn cliff(out: f32, wide: f32) -> f32 {
    let t = out / wide;
    0.55 * smoothstep(0.0, 0.40, t) + 0.45 * smoothstep(0.52, 1.0, t)
}

/// How far up the cliffs `p` lies: 0 on the floor, 1 on the mountains.
fn rise(p: Vec2, cell: f32) -> f32 {
    // Buttresses and gullies.
    let fine = 1.0 - smoothstep(9.0, 26.0, cell);
    let ribs = (13.0 * noise(12, p, 105.0) + 11.0 * noise(13, p, 43.0)) * fine;
    // A slot this narrow opens little by little as the ground gets finer.
    let cut = (1.0 - (cell.max(1.0).log2() - 6.0) * 0.26).clamp(0.0, 1.0);
    let slot = 1.0 - cut * (1.0 - cliff(-gorge(p) + ribs * 0.4, GORGE_CLIFF_M));
    cliff(-hollow(p) + ribs, CLIFF_M).min(slot)
}

/// Where the fall from the southern cliff comes down.
fn pool() -> Vec2 {
    static AT: OnceLock<Vec2> = OnceLock::new();
    *AT.get_or_init(|| {
        let mut y = -900.0;
        while y > -1_800.0 && hollow(Vec2::new(course(y), y)) > 26.0 {
            y -= 2.0;
        }
        Vec2::new(course(y), y)
    })
}

/// Distance to the edge of the water, positive in it: the pool under the fall, and the creek from there.
fn water(p: Vec2) -> f32 {
    let from = pool();
    let ragged = 2.5 * noise(7, p, 14.0);
    let still = 21.0 + ragged * 1.6 - p.distance(from);
    if p.y < from.y || p.y > 3_900.0 {
        return still;
    }
    let aside = course(p.y) + 7.0 * smoothstep(GORGE_M - 200.0, GORGE_M + 200.0, p.y);
    let half = 2.6 * (1.0 - smoothstep(3_300.0, 3_900.0, p.y)) + ragged * 0.3;
    still.max(half - (p.x - aside).abs() * 0.9)
}

fn clearing() -> Vec2 {
    Vec2::new(course(0.0) - 44.0, 0.0)
}

/// Distance to the middle of the trail.
fn trail(p: Vec2) -> f32 {
    if p.y < 0.0 {
        return f32::MAX;
    }
    let inside = 1.0 - smoothstep(GORGE_M - 200.0, GORGE_M + 200.0, p.y);
    let aside = -5.0 - (11.0 + 10.0 * (p.y / 90.0).sin()) * inside;
    (p.x - course(p.y) - aside).abs()
}

pub(crate) struct Place {
    pub height: f32,
    pub ground: Option<Ground>,
    /// Distance to the edge of the water, positive in it.
    pub water: f32,
    /// How far the landform is drawn at this scale.
    pub weight: f32,
    /// Share of the damp and shelter of the hollow.
    pub damp: f32,
}

/// How much of the climate of the Valley there is at `xy`.
pub(crate) fn lush(xy: DVec2) -> f32 {
    let p = (xy - CENTER).as_vec2();
    1.0 - smoothstep(1_500.0, 3_600.0, p.x.hypot(p.y / LONG))
}

/// The ground at `rel` from the middle, where the land without the Valley is `base_h` high.
pub(crate) fn landform(rel: Vec2, cell: f32, base_h: f32) -> Option<Place> {
    if rel.x.abs() > END_M || rel.y.abs() > END_M + 200.0 {
        return None;
    }
    let weight = 1.0 - smoothstep(7.0, 11.0, cell.log2());
    if weight <= 0.0 {
        return None;
    }
    let (inside, up) = (hollow(rel), rise(rel, cell));
    let r = rel.x.hypot(rel.y / LONG);
    let away = (rel.x - course(rel.y)).abs();
    let saddle =
        1.0 - 0.85 * (1.0 - smoothstep(150.0, 900.0, away)) * smoothstep(0.0, 700.0, rel.y);
    // Ridges run together here from all sides.
    let ridge = |k: u64, size: f64| 1.0 - (noise(k, rel, size) * 2.2).abs().min(1.0);
    let crags = 40.0
        + 230.0 * ridge(8, 1_300.0) * (0.6 + 0.6 * noise(14, rel, 2_100.0).abs())
        + 60.0 * ridge(9, 420.0);
    let end = 3_300.0 + 700.0 * noise(15, rel, 1_500.0);
    // The land is lower in the north, the cliffs are not.
    let lack = (FLOOR_Z + 215.0 - base_h).max(0.0) * (1.0 - smoothstep(1_500.0, 3_000.0, r));
    let rim = base_h + lack + crags * (1.0 - smoothstep(1_300.0, end, r)) * saddle;

    let water = water(rel);
    // Low mounds under the trees, and scree at the foot of the cliffs.
    let bank = smoothstep(4.0, 60.0, -water) * (1.0 - smoothstep(700.0, GORGE_M, rel.y));
    let mounds = 8.0 + 11.0 * noise(10, rel, 260.0) + 3.0 * noise(11, rel, 70.0);
    let scree = 34.0 * (1.0 - smoothstep(0.0, 240.0, inside));
    let floor = FLOOR_Z + (mounds + scree) * bank;
    let floor = floor + (base_h - floor) * smoothstep(2_400.0, END_M, rel.y);
    let bed = 0.6 * (1.0 - smoothstep(0.0, 3.5, -water));
    let height = floor - bed + (rim - floor) * up;

    let wet = water > 0.0 && cell < 3.0 && up < 0.02;
    let on_ledge = (0.545..0.56).contains(&up);
    let ground = if wet {
        Some(Ground::PurelakeWater)
    } else if cell < 4.0 && trail(rel) < 1.5 && rel.y < 3_900.0 && up < 0.05 {
        Some(Ground::TroddenEarth)
    } else if (0.05..0.97).contains(&up) && !on_ledge {
        Some(Ground::HighlandRock)
    } else {
        (up < 0.6 && rel.y < 2_300.0 + 400.0 * noise(16, rel, 90.0)).then_some(Ground::ShinGrass)
    };
    Some(Place {
        height: base_h + (height - base_h) * weight,
        ground: ground.filter(|_| weight > 0.45),
        water: if wet { water } else { water.min(-0.1) },
        weight,
        damp: (1.0 - up) * weight * (1.0 - smoothstep(2_400.0, END_M, rel.y)),
    })
}

/// How densely trees and lower plants stand at `xy`, `0..1` each.
pub(crate) fn growth(xy: DVec2) -> (f32, f32) {
    let p = (xy - CENTER).as_vec2();
    let r = p.x.hypot(p.y / LONG);
    if r > END_M {
        return (0.10, 0.35);
    }
    let (inside, up, wet) = (hollow(p), rise(p, 1.0), -water(p));
    if up > 0.02 {
        // Bare cliffs, then the outer slopes, which lose their woods as they leave the shelter.
        let brink = smoothstep(0.985, 1.0, up);
        let far = smoothstep(1_500.0, 3_400.0, r);
        let ledge = if (0.54..0.57).contains(&up) { 0.5 } else { 0.0 };
        return (
            (0.62 - 0.52 * far) * brink,
            ((0.8 - 0.45 * far) * brink).max(ledge),
        );
    }
    let way = trail(p);
    let open = p.distance(clearing());
    if way < 2.4 || open < 9.0 || wet < 0.5 {
        return (0.0, 0.0);
    }
    let edge = smoothstep(CLEARING_M - 14.0, CLEARING_M, open);
    // Nothing tall in the gorge.
    let tall = smoothstep(0.0, 25.0, inside) * smoothstep(2.4, 5.0, way.min(wet)) * edge;
    (tall.powi(2), 0.30 + 0.70 * edge)
}

/// The fall into the pool as points on the finished ground, `z` above it at the first one.
pub(crate) fn fall(height: impl Fn(DVec2) -> f32) -> (DVec2, Vec<glam::Vec4>) {
    let foot = pool();
    let mut points = Vec::new();
    let mut y = foot.y - CLIFF_M * 1.25;
    let source = CENTER + Vec2::new(foot.x, y).as_dvec2();
    let ground = height(source);
    while y < foot.y - 4.0 {
        let x = foot.x + 3.0 * (y / 23.0).sin();
        let z = height(CENTER + Vec2::new(x, y).as_dvec2()) - ground;
        let wide = 12.0 + 3.0 * (y / 31.0).sin();
        points.push(Vec3::new(x - foot.x, y - foot.y + CLIFF_M * 1.25, z + 3.0).extend(wide));
        y += 7.0;
    }
    points.push(Vec3::new(0.0, y - foot.y + CLIFF_M * 1.25, FLOOR_Z - 0.4 - ground).extend(9.0));
    // A sheet of water needs a point only where the rock turns.
    let mut kept = vec![points[0]];
    let mut at = 0;
    while at + 1 < points.len() {
        let straight = |to: &usize| {
            let (a, b) = (points[at].truncate(), points[*to].truncate());
            (at + 1..*to).all(|k| {
                let p = points[k].truncate();
                let on = a + (b - a) * ((p - a).dot(b - a) / (b - a).length_squared());
                p.distance(on) < 7.0
            })
        };
        at = (at + 1..points.len())
            .rev()
            .find(straight)
            .unwrap_or(at + 1);
        kept.push(points[at]);
    }
    // Water only ever runs down.
    for k in 1..kept.len() {
        kept[k].z = kept[k].z.min(kept[k - 1].z - 0.05);
    }
    (source, kept)
}

/// Vines on the cliffs, and moss that hangs from the trees along the ways.
pub(crate) fn emit<F: FnMut(DVec2) -> f32>(node: EmitArea, height: &mut F, out: &mut Vec<Solid>) {
    let middle = (node.origin + DVec2::splat(node.size * 0.5) - CENTER).as_vec2();
    if node.lod < 12 || middle.abs().max_element() > END_M + node.size as f32 {
        return;
    }
    // About as high as the cliffs are, which is enough to find one's way on them.
    let level = |xy: DVec2| 380.0 * rise((xy - CENTER).as_vec2(), 1.0);
    let lattice = |cell: f64, reach: f64, seed: u64, place: &mut dyn FnMut(DVec2, u64)| {
        let from = ((node.origin - reach) / cell).floor().as_i64vec2();
        let to = ((node.origin + node.size + reach) / cell)
            .floor()
            .as_i64vec2();
        for (y, x) in (from.y..=to.y).flat_map(|y| (from.x..=to.x).map(move |x| (y, x))) {
            let mut roll = hash2(seed, x, y);
            let jitter = DVec2::new(unit(&mut roll) as f64, unit(&mut roll) as f64);
            place((DVec2::new(x as f64, y as f64) + jitter) * cell, roll);
        }
    };
    lattice(9.0, 20.0, 0x7A11_0001, &mut |xy, mut roll| {
        let up = rise((xy - CENTER).as_vec2(), 1.0);
        if !(0.02..0.98).contains(&up) || unit(&mut roll) > 0.75 {
            return;
        }
        if let Some(v) = vine(xy, &level, height, 26.0, &mut roll) {
            let tint = v.tint.map(|c| c * 0.9);
            let mesh = (Shape::Vines, Material::Canvas);
            put(node, out, v.at, v.rot, v.half, mesh, tint, 12);
        }
    });
    lattice(6.5, 0.0, 0x7A11_0002, &mut |xy, mut roll| {
        let p = (xy - CENTER).as_vec2();
        let beside = trail(p)
            .min(-water(p))
            .min((p.distance(clearing()) - CLEARING_M).abs());
        if !(6.5..26.0).contains(&beside) || unit(&mut roll) > 0.5 || hollow(p) < 30.0 {
            return;
        }
        let top = 8.0 + 5.0 * unit(&mut roll);
        let half = Vec3::new(
            0.9 + 1.3 * unit(&mut roll),
            0.3,
            1.3 + 2.0 * unit(&mut roll),
        );
        let at = xy.extend((height(xy) + top - half.z) as f64);
        let yaw = unit(&mut roll) * std::f32::consts::TAU;
        let shade = 0.7 + 0.5 * unit(&mut roll);
        let tint = [0.34, 0.46, 0.26].map(|c| c * shade);
        // The mesh has one side only.
        for turn in [0.0, std::f32::consts::PI] {
            let rot = Quat::from_rotation_z(yaw + turn);
            let mesh = (Shape::Vines, Material::Canvas);
            put(
                node,
                out,
                at + (rot * Vec3::NEG_Y * 0.02).as_dvec3(),
                rot,
                half,
                mesh,
                tint,
                13,
            );
        }
    });
}

/// Eye and target for a look over the trees to the fall in the southern cliffs.
pub fn valley_overlook() -> (DVec3, DVec3) {
    let (eye, foot) = (Vec2::new(-10.0, -840.0), pool());
    let at = |p: Vec2, up: f32| (CENTER + p.as_dvec2()).extend((FLOOR_Z + up) as f64);
    (at(eye, 72.0), at(foot, 105.0))
}

/// A point of the trail `y` metres north of the middle, and one 40 m farther in.
pub fn valley_trail(y: f32) -> (DVec2, DVec2) {
    let on = |y: f32| {
        let inside = 1.0 - smoothstep(GORGE_M - 200.0, GORGE_M + 200.0, y);
        let aside = -5.0 - (11.0 + 10.0 * (y / 90.0).sin()) * inside;
        CENTER + Vec2::new(course(y) + aside, y).as_dvec2()
    };
    (on(y), on(y - 40.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geology::geo_sample;
    use crate::tests::real_world;

    #[test]
    fn cliffs_close_the_hollow_and_a_trail_leads_in() {
        let Some(world) = real_world() else { return };
        let z = |p: DVec2| geo_sample(world, p).height;
        // Every way out but one goes up a cliff.
        let mut open = Vec::new();
        for k in 0..720 {
            let d = Vec2::from_angle((k as f32 * 0.5).to_radians());
            let top = (0..60)
                .map(|i| z(CENTER + (d * (900.0 + i as f32 * 20.0)).as_dvec2()))
                .fold(f32::MIN, f32::max);
            if top < FLOOR_Z + 150.0 {
                open.push(k as f32 * 0.5);
            }
        }
        assert!(!open.is_empty() && open.len() < 16, "open towards {open:?}");
        assert!(open.iter().all(|a| (80.0..100.0).contains(a)), "{open:?}");

        // From the camp to the clearing without a step too high, with no plant and no water on it.
        let mut last = None;
        for y in (30..4_350).rev() {
            let (p, _) = valley_trail(y as f32);
            let g = geo_sample(world, p);
            assert!(!g.is_water, "water on the trail at {y}");
            assert_eq!(growth(p).0, 0.0, "a tree on the trail at {y}");
            if let Some(before) = last {
                let step: f32 = g.height - before;
                assert!(step.abs() < 0.6, "a step of {step} m at {y}");
            }
            last = Some(g.height);
        }

        // Closed woods nearly everywhere else.
        let dense = (0..400)
            .filter(|k| {
                let p = Vec2::from_angle(*k as f32 * 2.4) * (900.0 * (*k as f32 / 400.0).sqrt());
                growth(CENTER + p.as_dvec2()).0 > 0.9
            })
            .count();
        assert!(dense > 350, "{dense} of 400");
    }
}
