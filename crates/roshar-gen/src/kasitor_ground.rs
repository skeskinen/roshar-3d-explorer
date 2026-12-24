//! The ground of Kasitor: a round bay that opens to the north west between two horns of land, and around it a
//! city that climbs in three tiers like the seats of a theatre. The buildings are in `city::kasitor`.

use glam::{DVec2, Vec2};

use crate::noise::smoothstep;

pub(crate) const CENTER: DVec2 = DVec2::new(1_272_050.0, 2_383_500.0);
/// Middle of the bay, from there, and how far the quay is from it.
pub(crate) const BAY: Vec2 = Vec2::new(-396.0, 396.0);
pub(crate) const QUAY_M: f32 = 430.0;
pub(crate) const QUAY_Z: f32 = 4.2;
/// The horns end in these directions, measured as `way` does, and are twice this wide there.
pub(crate) const END: f32 = 2.2;
pub(crate) const TIP_M: f32 = 32.0;
/// Brinks of the upper tiers, from the quay, and how much higher the ground is behind them.
pub(crate) const BRINKS: [(f32, f32); 2] = [(210.0, 4.5), (400.0, 5.0)];
/// Directions of the avenues that lead up on ramps.
pub(crate) const AVENUES: [f32; 3] = [-0.785, 0.0, 0.785];
pub(crate) const AVENUE_HALF_M: f32 = 8.0;
const FACE_M: f32 = 3.0;
/// From the quay to the edge of the city.
const CITY_M: f32 = 600.0;
/// Land this far around differs from what it was.
const REACH_M: f32 = 1_640.0;

/// Which way from the middle of the bay: 0 is south east, up through the middle of the city, and it grows
/// towards the north east.
pub(crate) fn way(a: f32) -> Vec2 {
    Vec2::from_angle(a - std::f32::consts::FRAC_PI_4)
}

/// Place in the city in a direction and so far from the quay.
pub(crate) fn at(a: f32, d: f32) -> Vec2 {
    BAY + way(a) * (QUAY_M + d)
}

/// Direction and distance from the quay, less than 0 on the water.
pub(crate) fn polar(p: Vec2) -> (f32, f32) {
    let v = p - BAY;
    let a = way(0.0).perp_dot(v).atan2(way(0.0).dot(v));
    (a, v.length() - QUAY_M)
}

/// How far the land reaches from the quay.
pub(crate) fn depth(a: f32) -> f32 {
    let a = a.abs();
    let horn = 130.0 + (2.0 * TIP_M - 130.0) * smoothstep(1.6, END, a);
    CITY_M + (horn - CITY_M) * smoothstep(0.87, 1.6, a)
}

/// Share of the height of the tiers: the horns are low.
fn tiers(a: f32) -> f32 {
    1.0 - smoothstep(0.85, 1.35, a.abs())
}

fn beside(p: Vec2) -> f32 {
    let v = p - BAY;
    (AVENUES.iter())
        .filter(|&&a| v.dot(way(a)) > 0.0)
        .map(|&a| v.perp_dot(way(a)).abs())
        .fold(f32::MAX, f32::min)
}

/// Whether `p` is on the wall below a tier.
pub(crate) fn on_face(p: Vec2) -> bool {
    let (a, d) = polar(p);
    tiers(a) > 0.1
        && beside(p) > AVENUE_HALF_M
        && (BRINKS.iter()).any(|(b, _)| (d - b - FACE_M * 0.5).abs() < FACE_M * 0.5 + 0.8)
}

pub(crate) struct Crescent {
    pub height: f32,
    pub weight: f32,
}

/// Height of the ground at `p` from the centre, where the land around is `base` high.
pub(crate) fn crescent(p: Vec2, cell_m: f32, base: f32) -> Option<Crescent> {
    let (a, d) = polar(p);
    if d > REACH_M - QUAY_M {
        return None;
    }
    let near = 1.0 - smoothstep(6.0, 11.0, cell_m.max(1.0).log2());
    if near <= 0.0 {
        return None;
    }
    let turn = a.abs();
    let road = 1.0 - smoothstep(AVENUE_HALF_M, AVENUE_HALF_M + 1.2 + cell_m, beside(p));
    let mut climb = 6.5 * smoothstep(46.0, CITY_M, d);
    for (brink, high) in BRINKS {
        let wall = smoothstep(0.0, FACE_M.max(cell_m * 1.4), d - brink);
        let ramp = smoothstep(-36.0, 36.0, d - brink);
        climb += high * (wall + (ramp - wall) * road);
    }
    let land = QUAY_Z + climb * tiers(a);

    let open = 1.0 - smoothstep(0.0, 500.0, d);
    let sea = base.min(-4.0) + (-11.0 - base.min(-4.0)) * open;
    let steep = FACE_M.max(cell_m * 1.4);
    let (height, weight) = if turn > END {
        // Around the ends of the horns.
        let tip = at(END.copysign(a), TIP_M);
        let off = smoothstep(0.0, 12.0, p.distance(tip) - TIP_M);
        let far = smoothstep(0.0, REACH_M - QUAY_M, d);
        let water = sea + (base - sea) * far;
        (land + (water - land) * off, 1.0 - far)
    } else if d < 0.0 {
        let bed = -6.0 - 5.0 * smoothstep(0.0, 160.0, -d);
        (land + (bed - land) * smoothstep(0.0, steep, -d), 1.0)
    } else {
        // Inland the hill runs out slowly, along the horns the shore is short.
        let coast = smoothstep(0.87, 1.5, turn);
        let long = 560.0 + (46.0 - 560.0) * coast;
        let around = base + (sea - base) * smoothstep(1.45, 1.95, turn);
        let off = smoothstep(0.0, long, d - depth(a));
        let far = smoothstep(0.0, REACH_M - QUAY_M, d);
        let water = smoothstep(1.45, 1.95, turn) * (1.0 - far);
        (land + (around - land) * off, (1.0 - off).max(water))
    };
    Some(Crescent {
        height: base + (height - base) * near,
        weight: near * weight,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_city_climbs_around_a_deep_bay() {
        let z = |a: f32, d: f32| crescent(at(a, d), 1.0, 3.0).unwrap().height;
        for k in -8..=8 {
            let a = k as f32 * 0.1;
            assert!((z(a, 20.0) - QUAY_Z).abs() < 0.05);
            assert!(z(a, -8.0) < -5.5, "water at the quay");
            assert!(z(a, 230.0) > z(a, 190.0) + 1.0);
            assert!(z(a, 560.0) > 13.0);
        }
        for a in AVENUES {
            for d in 0..620 {
                let step = (z(a, d as f32 + 1.0) - z(a, d as f32)).abs();
                assert!(step < 0.2, "avenue {a} at {d}: {step}");
            }
        }
        // The mouth is open and the horns are dry.
        assert!(z(2.6, 60.0) < -4.0 && z(-3.0, 300.0) < -3.5);
        for a in [-2.15, -1.8, 1.8, 2.15] {
            assert!(z(a, 30.0) > 4.0);
        }
        let (a, d) = polar(at(0.4, 77.0));
        assert!((a - 0.4).abs() < 1e-3 && (d - 77.0).abs() < 1e-2);
    }
}
