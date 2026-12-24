//! The ground of Vedenar: cliffs over the Tarat Sea, and on them a six-sided city that goes up in grand
//! terraces to the palace, with round garden terraces standing on the middle one. The buildings are in
//! `city::vedenar`.

use std::f32::consts::{FRAC_PI_3, TAU};

use glam::{DVec2, Vec2};
use roshar_pack::Ground;

use crate::noise::{grad_noise2, smoothstep, splitmix64};

pub(crate) const CENTER: DVec2 = DVec2::new(3_303_600.0, 1_096_000.0);
/// The palace, from there. The sides of the city face south, north and between.
pub(crate) const HEART: Vec2 = Vec2::new(0.0, 480.0);
/// From the heart to the middle of a side.
pub(crate) const SIDE_M: f32 = 812.0;
/// Round bastions at the corners.
pub(crate) const BASTION_M: f32 = 72.0;
/// Brinks of the middle and the upper terrace, measured as the sides are.
pub(crate) const BRINKS: [f32; 2] = [520.0, 235.0];
pub(crate) const LEVELS: [f32; 3] = [23.0, 32.0, 41.0];
/// The six gardens: how far from the heart, how wide, and how high. The first stands in the north and
/// carries the Oathgate.
pub(crate) const GARDEN_AT_M: f32 = 376.0;
pub(crate) const GARDEN_M: f32 = 76.0;
pub(crate) const GARDEN_Z: f32 = 38.5;
pub(crate) const GATE_Z: f32 = 47.0;
pub(crate) const AVENUE_HALF_M: f32 = 9.0;
/// Edge of the quay, along the side of the sea, and its height.
pub(crate) const QUAY_M: f32 = 952.0;
pub(crate) const QUAY_HALF_M: f32 = 330.0;
pub(crate) const QUAY_Z: f32 = 3.6;
const FACE_M: f32 = 3.0;

/// Direction of side `i`, with a gate in its middle. The first is the north.
pub(crate) fn side(i: usize) -> Vec2 {
    Vec2::from_angle(TAU * 0.25 + i as f32 * FRAC_PI_3)
}

/// Direction of the corner after side `i`.
pub(crate) fn corner(i: usize) -> Vec2 {
    Vec2::from_angle(TAU * 0.25 + (i as f32 + 0.5) * FRAC_PI_3)
}

pub(crate) fn garden(i: usize) -> Vec2 {
    HEART + side(i) * GARDEN_AT_M
}

pub(crate) fn garden_z(i: usize) -> f32 {
    if i == 0 { GATE_Z } else { GARDEN_Z }
}

/// Middle of the bastion after side `i`.
pub(crate) fn bastion(i: usize) -> Vec2 {
    HEART + corner(i) * (SIDE_M / (FRAC_PI_3 * 0.5).cos() - 14.0)
}

/// Distance from the heart as the sides see it.
fn six_sided(q: Vec2) -> f32 {
    (0..6).map(|i| q.dot(side(i))).fold(0.0, f32::max)
}

/// Nearest avenue: how far beside it.
fn beside(q: Vec2) -> f32 {
    (0..6)
        .filter(|&i| q.dot(side(i)) > 0.0)
        .map(|i| q.perp_dot(side(i)).abs())
        .fold(f32::MAX, f32::min)
}

/// Whether `p` is on the wall of a terrace or a garden.
pub(crate) fn on_face(p: Vec2) -> bool {
    let q = p - HEART;
    let h = six_sided(q);
    let open = beside(q) < AVENUE_HALF_M;
    BRINKS
        .iter()
        .any(|b| (h - b - FACE_M * 0.5).abs() < FACE_M * 0.5 + 0.8)
        && !open
        || (0..6).any(|i| (p.distance(garden(i)) - GARDEN_M - 1.5).abs() < 2.3)
}

pub(crate) struct Terraces {
    pub height: f32,
    pub weight: f32,
    pub cliff: Option<Ground>,
}

/// Height of the ground at `p` from the centre, where the land around is `base` high.
pub(crate) fn terraces(seed: u64, p: Vec2, cell_m: f32, base: f32) -> Option<Terraces> {
    let q = p - HEART;
    if q.length() > 1_900.0 {
        return None;
    }
    let near = 1.0 - smoothstep(6.0, 11.0, cell_m.max(1.0).log2());
    if near <= 0.0 {
        return None;
    }
    let world = CENTER + p.as_dvec2();
    let noise = |salt: u64, size: f64| {
        let w = smoothstep(cell_m * 1.2, cell_m * 2.4, size as f32);
        if w > 0.0 {
            grad_noise2(seed ^ salt, world / size) * w
        } else {
            0.0
        }
    };
    let h = six_sided(q);
    let road = 1.0 - smoothstep(AVENUE_HALF_M, AVENUE_HALF_M + 1.2 + cell_m, beside(q));
    // Down over a brink: a wall, or a ramp on the avenues.
    let down = |brink: f32, ramp: f32| {
        let wall = smoothstep(0.0, FACE_M.max(cell_m * 1.4), h - brink);
        let slope = smoothstep(-ramp * 0.5, ramp * 0.5, h - brink);
        wall + (slope - wall) * road
    };
    let mut city = LEVELS[2] + (LEVELS[1] - LEVELS[2]) * down(BRINKS[1], 74.0);
    city += (LEVELS[0] - LEVELS[1]) * down(BRINKS[0], 74.0);
    for i in 0..6 {
        let off = p.distance(garden(i)) - GARDEN_M;
        if off < 90.0 {
            let wall = 1.0 - smoothstep(0.0, FACE_M.max(cell_m * 1.4), off);
            city += (garden_z(i) - city) * wall;
        }
    }

    // What lies below: the land, and in the south the quay and the harbour.
    let south = -q.y;
    let harbour = 1.0 - smoothstep(QUAY_HALF_M - 10.0, QUAY_HALF_M + 60.0, q.x.abs());
    let mut land = base;
    if south > 0.0 {
        let quay = harbour * (1.0 - smoothstep(1_300.0, 1_500.0, south));
        let deep = smoothstep(QUAY_M, QUAY_M + 5.0 + cell_m, south);
        let shore = QUAY_Z + (-9.0 - QUAY_Z) * deep;
        land += (shore - land) * quay;
    }

    // The cliff, and the ramps that come up to the gates.
    let bastions = (0..6)
        .map(|i| p.distance(bastion(i)) - BASTION_M)
        .fold(f32::MAX, f32::min);
    let small = noise(0x5645_0002, 41.0);
    let mid = noise(0x5645_0001, 150.0);
    let out = (h - SIDE_M).min(bastions) - 16.0;
    let ragged = out + (small * 9.0 + mid * 8.0) * smoothstep(0.0, 14.0, out);
    let drop = smoothstep(0.0, 7.0 + (cell_m * 0.4).min(30.0), ragged);
    let ramp = smoothstep(0.0, QUAY_M - 40.0 - SIDE_M - 16.0, h - SIDE_M - 16.0);
    let fall = drop + (ramp - drop) * road;
    let mut height = city + (land - city) * fall;
    let steep = smoothstep(0.03, 0.2, drop) * (1.0 - smoothstep(0.8, 0.99, drop)) * (1.0 - road);
    let s = (height + mid * 9.0 + small * 3.0) / 7.0;
    let layer = smoothstep(0.30, 0.78, s.fract()) - s.fract();
    height += layer * 4.0 * steep * (1.0 - smoothstep(2.5, 6.0, cell_m));
    let band = ((height + mid * 5.0) / 6.0).floor();
    let rock = match splitmix64(seed ^ band as i64 as u64) % 4 {
        0 | 1 => Ground::HighlandRock,
        _ => Ground::Shale,
    };
    // The bay and the quay lie in the way of the natural shore, elsewhere the land is as it was.
    let bay = if south > 0.0 { harbour } else { 0.0 };
    let weight = near * (1.0 - fall).max(bay * (1.0 - smoothstep(1_300.0, 1_500.0, south)));
    Some(Terraces {
        height: base + (height - base) * near,
        weight,
        cliff: (steep > 0.3 && height - land > 1.0 && cell_m < 40.0).then_some(rock),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terraces_are_level_and_avenues_lead_up_to_the_palace() {
        let at = |q: Vec2| terraces(7, HEART + q, 1.0, 12.0).unwrap().height;
        for i in 0..6 {
            let turn = |a: f32| Vec2::from_angle(a).rotate(side(i));
            for (r, z) in [(700.0, LEVELS[0]), (490.0, LEVELS[1]), (150.0, LEVELS[2])] {
                assert!((at(turn(0.17) * r) - z).abs() < 0.01, "side {i} at {r}");
            }
            assert_eq!(at(garden(i) - HEART), garden_z(i));
            // Outside the garden, the avenue has no step.
            for (from, to) in [(470, 800), (200, 290)] {
                for r in from..to {
                    let step = (at(side(i) * r as f32) - at(side(i) * (r + 1) as f32)).abs();
                    assert!(step < 0.35, "side {i} at {r}: {step}");
                }
            }
        }
    }
}
