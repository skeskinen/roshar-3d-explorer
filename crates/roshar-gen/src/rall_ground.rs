//! The ground of Rall Elorim, the City of Shadows: a deep alcove in the lee of a mountain, the roof of rock
//! that reaches out over it (a solid, `Shape::Overhang`), the reservoir under its lip and the canals. The
//! buildings are in `city::rall`.

use std::f32::consts::TAU;

use glam::{DVec2, DVec3, Vec2, Vec3};
use roshar_pack::{Ground, Stream};

use crate::noise::{grad_noise2, smoothstep, splitmix64};

/// In the middle of the alcove, which opens to the west.
pub(crate) const CENTER: DVec2 = DVec2::new(1_615_500.0, 2_635_500.0);
pub(crate) const FLOOR_Z: f32 = 118.0;
/// To the rock face.
pub(crate) const ALCOVE_M: f32 = 660.0;
/// Of the brink of that face over the floor.
const BRINK_M: f32 = 334.0;
pub(crate) const RESERVOIR: Vec2 = Vec2::new(-60.0, 0.0);
pub(crate) const RESERVOIR_M: f32 = 125.0;
/// Of the round platform with the temple.
pub(crate) const PLATFORM_M: f32 = 40.0;
pub(crate) const WATER_Z: f32 = FLOOR_Z - 1.5;
/// The canal that goes round the reservoir.
pub(crate) const RING_M: f32 = 330.0;
pub(crate) const CANAL_HALF_M: f32 = 5.0;
/// Half the width of the roof, and half the height of its mesh around `ROOF_MID_M` over the floor.
pub const ROOF_M: f32 = 700.0;
pub const ROOF_HALF_M: f32 = 184.0;
pub(crate) const ROOF_MID_M: f32 = 172.0;
/// To the wall under the roof, where it meets it.
const WALL_M: f32 = 643.0;

/// Canals out from the reservoir: direction in degrees and how far they go from its middle.
pub(crate) const CANALS: [(f32, f32); 5] = [
    (180.0, 1_900.0),
    (133.0, 1_500.0),
    (227.0, 1_500.0),
    (76.0, 520.0),
    (284.0, 520.0),
];
/// Falls over the lip, by their place along it, and their width. The outer ones fall into the ring canal.
pub(crate) const FALLS: [(f32, f32); 5] = [
    (-304.0, 9.0),
    (-62.0, 12.0),
    (4.0, 26.0),
    (71.0, 8.0),
    (307.0, 11.0),
];

/// The lip of the roof: how far east it lies at `y`.
pub(crate) fn lip(y: f32) -> f32 {
    let a = y.abs();
    let ragged = 9.0 * (y / 41.0 + 1.0).sin() + 6.0 * (y / 17.3).sin();
    let calm = 1.0 - smoothstep(560.0, 690.0, a);
    48.0 + 46.0 * smoothstep(110.0, 300.0, a) - 90.0 * smoothstep(420.0, 690.0, a) + ragged * calm
}

/// Rough stone in level layers.
fn layered(z: f32, p: Vec2) -> f32 {
    let q = p.as_dvec2();
    let rough =
        grad_noise2(0x5241_4C01, q / 97.0) * 13.0 + grad_noise2(0x5241_4C02, q / 31.0) * 5.0;
    let s = (z + rough) / 11.0;
    let step = smoothstep(0.22, 0.78, s - s.floor()) - (s - s.floor());
    z + rough * 0.6 + step * 9.0
}

/// How far east the wall of the alcove or the root of the roof lies at `y`.
fn arc(y: f32, r: f32) -> f32 {
    (r * r - y * y).max(0.0).sqrt()
}

/// Underside of the roof at `y`, `back` from the lip at 0 to the wall at 1.
fn vault(y: f32, back: f32) -> f32 {
    let arch = 1.0 - (y / ROOF_M).abs().powi(4);
    126.0 + 104.0 * (1.0 - back.powf(2.8)) * arch
}

/// A point of the roof in metres from the centre of the floor: `along` from -1 to 1 from south to north,
/// `back` from the lip at 0 to the root at 1, `up` from the underside at 0 to the top at 1. In between it
/// only makes sense for the lip. The underside goes on down the wall of the alcove to the floor.
fn roof(along: f32, back: f32, up: f32) -> Vec3 {
    const WALL: f32 = 0.7;
    let y = along * ROOF_M;
    let front = lip(y).min(arc(y, ROOF_M));
    let spring = arc(y, WALL_M).max(front);
    let low = if back < WALL {
        let t = back / WALL;
        let p = Vec2::new(front + (spring - front) * t, y);
        p.extend(layered(vault(y, t), p))
    } else {
        let t = (back - WALL) / (1.0 - WALL);
        let foot = Vec2::new(spring, y);
        let z = layered(vault(y, 1.0), foot) * (1.0 - t) - 5.0 * t;
        let rough = grad_noise2(0x5241_4C03, DVec2::new(y as f64, z as f64) / 43.0);
        let out = foot.normalize_or(Vec2::X) * (12.0 * (t * TAU * 0.25).sin() + rough * 7.0 - 3.0);
        let p = foot + out;
        Vec3::new(p.x, p.y.clamp(-ROOF_M, ROOF_M), z)
    };
    let p = Vec2::new(front + (arc(y, ROOF_M) - front) * back, y);
    let brow = vault(y, 0.0) + 52.0;
    let over = brow + (320.0 - brow) * smoothstep(0.0, 0.55, back);
    let high = p.extend(layered(over, p + 900.0));
    let bulge = 1.0 - (up * 2.0 - 1.0).powi(2);
    let face = (1.0 - smoothstep(0.0, 0.02, back)) * bulge * 4.0;
    low.lerp(high, up) - Vec3::X * face
}

/// The same, for a mesh in `[-1..1]`.
pub fn overhang(along: f32, back: f32, up: f32) -> Vec3 {
    let p = roof(along, back, up);
    Vec3::new(p.x / ROOF_M, p.y / ROOF_M, (p.z - ROOF_MID_M) / ROOF_HALF_M)
}

/// Height of the underside of the roof over the floor, where there is a roof.
pub(crate) fn headroom(p: Vec2) -> Option<f32> {
    let front = lip(p.y);
    let back = (p.x - front) / (arc(p.y, WALL_M) - front).max(1.0);
    (p.x > front && p.length() < ALCOVE_M).then(|| layered(vault(p.y, back.min(1.0)), p))
}

/// Whether `p` lies up on the mountain, where nobody ploughs.
pub(crate) fn on_mountain(p: Vec2) -> bool {
    let far = p.y.abs();
    p.length() > ALCOVE_M - 10.0 && p.x > front(far) - 60.0 && p.x < 8_000.0 && far < 7_000.0
}

/// Of the mountain, on both sides of the alcove.
fn front(far: f32) -> f32 {
    let shoulder = 1.0 - smoothstep(ALCOVE_M + 40.0, ALCOVE_M + 260.0, far);
    20.0 - 50.0 * shoulder + 1_500.0 * smoothstep(900.0, 4_800.0, far)
}

/// How far shadows have to reach at least for an eye at `eye`, so that the city lies in the shade of the
/// roof to its far end. Zero elsewhere.
pub fn shade_reach_m(eye: DVec3) -> f32 {
    let d = eye.truncate().distance(CENTER) as f32;
    (1_300.0 + d) * (1.0 - smoothstep(4_000.0, 6_000.0, d))
}

/// Where a fall comes down.
pub(crate) fn fall_foot(i: usize) -> Vec2 {
    let (y, _) = FALLS[i];
    Vec2::new(lip(y) - 32.0, y)
}

/// The falls: a run over the roof, then down past its lip.
pub(crate) fn falls() -> impl Iterator<Item = Stream> {
    FALLS.iter().enumerate().map(|(i, &(y, wide))| {
        let along = y / ROOF_M;
        let mut points = Vec::new();
        for k in (0..=6).rev() {
            let p = roof(along, k as f32 * 0.035, 1.0);
            points.push((p + Vec3::Z * 1.4).extend(wide * 0.8));
        }
        // Water only ever runs down.
        for k in (0..points.len() - 1).rev() {
            points[k].z = points[k].z.max(points[k + 1].z + 0.4);
        }
        let foot = fall_foot(i);
        points.push(foot.extend(WATER_Z - FLOOR_Z + 0.2).extend(wide * 1.25));
        Stream { points }
    })
}

/// Distance to the edge of the water, positive in it.
pub(crate) fn water(p: Vec2) -> f32 {
    let q = p - RESERVOIR;
    let r = q.length();
    let basin = (RESERVOIR_M - r).min(r - PLATFORM_M);
    let ring = CANAL_HALF_M - (r - RING_M).abs();
    let mut best = basin.max(ring);
    for (deg, long) in CANALS {
        let d = Vec2::from_angle(deg.to_radians());
        let t = q.dot(d);
        if t > RESERVOIR_M - 4.0 {
            best = best.max((CANAL_HALF_M - q.perp_dot(d).abs()).min(long - t));
        }
    }
    for i in [0, FALLS.len() - 1] {
        best = best.max(24.0 - p.distance(fall_foot(i)));
    }
    best
}

pub(crate) struct Alcove {
    pub height: f32,
    pub weight: f32,
    pub ground: Option<Ground>,
    /// As `water`.
    pub water: f32,
}

struct Relief {
    height: f32,
    /// `0..1` up the cliff, and up to the summits.
    face: f32,
    climb: f32,
    /// Of the plain around it, and of the mountain.
    level: f32,
    reach: f32,
    mid: f32,
}

fn relief(seed: u64, p: Vec2, cell_m: f32, base: f32) -> Relief {
    let r = p.length();
    let world = CENTER + p.as_dvec2();
    let noise = |salt: u64, size: f64| {
        let w = smoothstep(cell_m * 1.2, cell_m * 2.4, size as f32);
        if w > 0.0 {
            grad_noise2(seed ^ salt, world / size) * w
        } else {
            0.0
        }
    };
    let far = p.y.abs();
    let broad = noise(0x5241_0001, 1_900.0);
    let mid = noise(0x5241_0002, 420.0);
    let small = noise(0x5241_0003, 120.0);
    let fine = noise(0x5241_0004, 37.0);

    // The front of the mountain, with the alcove cut into it.
    let away = smoothstep(ALCOVE_M, ALCOVE_M + 1_100.0, far);
    let front = front(far) + (broad * 700.0 + mid * 190.0) * away;
    let rough = (small * 26.0 + fine * 8.0) * (1.0 - smoothstep(3.5, 7.5, cell_m.max(1.0).log2()));
    let into = (r - ALCOVE_M).min(p.x - front + rough * smoothstep(60.0, 400.0, far - ALCOVE_M));
    let wide =
        16.0 + (cell_m * 0.16).min(20.0) + 330.0 * smoothstep(-40.0, 1_000.0, far - ALCOVE_M);
    let face = smoothstep(0.0, wide, into);
    let brink = BRINK_M * (1.0 - 0.72 * smoothstep(900.0, 5_200.0, far));

    // Above, up to the summits, and down behind them.
    let back = 1.0 - smoothstep(2_600.0, 8_000.0, p.x);
    let ends = 1.0 - smoothstep(1_200.0, 7_600.0, far);
    // Crests on all scales, the smaller ones on the flanks of the greater.
    let mut ridges = 0.0;
    let mut weight = 1.0;
    for (k, size) in [2_600.0, 1_150.0, 530.0, 240.0, 110.0]
        .into_iter()
        .enumerate()
    {
        let seen = smoothstep(cell_m * 1.5, cell_m * 3.0, size as f32);
        let n = 1.0 - (noise(0x5241_0010 + k as u64, size) * 1.9).abs().min(1.0);
        let crest = 0.42 + (n * n - 0.42) * seen;
        ridges += crest * weight * 0.52;
        weight *= 0.42 + 0.22 * crest;
    }
    let climb = smoothstep(30.0, 2_700.0, into) * back * ends;
    let summit = climb * (300.0 + 900.0 * ridges)
        + climb.min(0.25) * 4.0 * (mid * 46.0 + small * 14.0 + fine * 3.0);

    // The floor, and a gentle way down from it to the plain.
    let level = 1.0 - smoothstep(960.0, 2_100.0, r);
    let land = base + (FLOOR_Z - base) * level;
    let mut height = land + (brink * face * (0.25 + 0.75 * back) + summit) * ends.max(level);
    let steep = smoothstep(0.02, 0.12, face) * (1.0 - smoothstep(0.93, 1.0, face));
    let s = (height + mid * 14.0 + small * 6.0) / 13.0;
    let layer = smoothstep(0.30, 0.78, s - s.floor()) - (s - s.floor());
    height +=
        layer * 7.0 * steep * (1.0 - smoothstep(3.0, 8.0, cell_m)) * smoothstep(30.0, 120.0, wide);

    Relief {
        height,
        face,
        climb,
        level,
        reach: back.min(ends),
        mid,
    }
}

/// Height of the ground at `p` from the centre, where the land around is `base` high.
pub(crate) fn alcove(seed: u64, p: Vec2, cell_m: f32, base: f32) -> Option<Alcove> {
    if p.length() > 9_500.0 {
        return None;
    }
    let near = 1.0 - smoothstep(8.0, 13.0, cell_m.max(1.0).log2());
    if near <= 0.0 {
        return None;
    }
    let at = relief(seed, p, cell_m, base);
    // Canals are only drawn where cells are fine enough for a clean edge.
    let water = if cell_m < 4.5 && at.face <= 0.0 {
        water(p)
    } else if cell_m < 40.0 {
        (RESERVOIR_M - p.distance(RESERVOIR)).min(p.distance(RESERVOIR) - PLATFORM_M)
    } else {
        -99.0
    };
    let height = if water > 0.0 { WATER_Z } else { at.height };
    let mountain = at.face + at.climb;
    let mut ground = None;
    if water > 0.0 {
        ground = Some(Ground::PurelakeWater);
    } else if mountain > 0.0 && cell_m < 300.0 {
        // Bare rock in layers wherever it is steep.
        let step = cell_m.max(9.0);
        let [e, n] = [Vec2::X, Vec2::Y].map(|d| relief(seed, p + d * step, cell_m, base).height);
        let slope = Vec2::new(e - at.height, n - at.height).length() / step;
        let band = ((at.height + at.mid * 22.0) / 14.0).floor();
        let layer = splitmix64(seed ^ band as i64 as u64) % 5;
        let bare = 0.50 + 0.05 * layer as f32 + at.mid * 0.12;
        ground =
            (slope > bare * (1.0 - 0.3 * smoothstep(30.0, 200.0, cell_m))).then_some(match layer {
                0..=2 => Ground::HighlandRock,
                _ => Ground::Shale,
            });
    }
    let weight = near * at.level.max(smoothstep(0.0, 0.2, mountain) * at.reach);
    Some(Alcove {
        height: base + (height - base) * near,
        weight,
        ground,
        water,
    })
}

/// Direction from the centre for `deg` degrees north of east.
pub(crate) fn toward(deg: f32) -> Vec2 {
    Vec2::from_angle(deg / 360.0 * TAU)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roof_rests_in_the_mountain_and_water_falls_into_water() {
        let at = |p: Vec2| alcove(7, p, 1.0, 105.0).unwrap();
        assert_eq!(at(Vec2::new(300.0, 100.0)).height, FLOOR_Z);
        for i in -14..=14 {
            let a = toward(i as f32 * 5.0);
            // The rock face stands as high as the root of the roof.
            assert!(at(a * (ROOF_M - 1.0)).height - FLOOR_Z > 300.0, "{a}");
            let p = a * (ALCOVE_M - 4.0);
            assert!(at(p).height - FLOOR_Z < 2.0 && headroom(p).unwrap() > 90.0);
        }
        for (i, s) in falls().enumerate() {
            assert!(water(fall_foot(i)) > 8.0, "fall {i}");
            assert!(s.points.windows(2).all(|w| w[1].z < w[0].z));
        }
        assert!(water(RESERVOIR) < 0.0 && at(RESERVOIR).height == FLOOR_Z);
        for along in -20..=20 {
            for back in 0..=20 {
                for up in [0.0, 0.5, 1.0] {
                    let p = overhang(along as f32 / 20.0, back as f32 / 20.0, up);
                    assert!(p.abs().max_element() <= 1.0, "{p}");
                }
            }
        }
    }
}
