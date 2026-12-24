//! The ground of Narak: the round plateau of the Oathgate, two more beside it and the great crescent around them,
//! with chasms between them and all around. What stands on them is in `city::narak`.

use std::f32::consts::{PI, TAU};

use glam::{DVec2, Vec2};

use crate::{city::CityGround, noise::smoothstep};

pub(crate) const CENTER: DVec2 = DVec2::new(4_501_504.0, 937_984.0);
/// Middle and radius: the plateau of the Oathgate, the southern and the northern one.
pub(crate) const TWO: (Vec2, f32) = (Vec2::new(-160.0, 0.0), 122.0);
pub(crate) const THREE: (Vec2, f32) = (Vec2::new(-340.0, -210.0), 122.0);
pub(crate) const FOUR: (Vec2, f32) = (Vec2::new(-120.0, 270.0), 115.0);
/// The crescent lies around the Oathgate: from and to this far away, and between these directions.
pub(crate) const PRIME: (f32, f32) = (172.0, 485.0);
pub(crate) const PRIME_ENDS: (f32, f32) = (-1.73, 0.88);
/// Width of the chasm around all of them.
pub(crate) const MOAT_M: f32 = 34.0;
/// Streets of the crescent: how far from the Oathgate, and in which directions, both with half their width.
pub(crate) const ARCS: [(f32, f32); 3] = [(212.0, 5.0), (296.0, 4.0), (384.0, 4.0)];
pub(crate) const RAYS: [(f32, f32); 5] = [
    (-1.57, 4.0),
    (-1.05, 4.0),
    (-0.52, 4.0),
    (0.0, 6.5),
    (0.52, 4.0),
];
/// The old tower, and the place around it.
pub(crate) const SPIRE: Vec2 = Vec2::new(182.0, 0.0);
pub(crate) const SPIRE_PLACE_M: f32 = 40.0;
/// The last stretch of the road from the warcamps, towards the settlement.
pub(crate) const ROAD: Vec2 = Vec2::new(0.973_4, -0.229_0);

/// Distance to the edge of the nearest plateau of the city, positive on it.
pub(crate) fn edge(p: Vec2) -> f32 {
    let round = |(c, r): (Vec2, f32)| r - p.distance(c);
    let q = p - TWO.0;
    let r = q.length();
    let (r0, r1) = PRIME;
    let (a0, a1) = PRIME_ENDS;
    let off = (q.to_angle() - (a0 + a1) * 0.5 + PI).rem_euclid(TAU) - PI;
    let side = ((a1 - a0) * 0.5 - off.abs()) * r.max(r0);
    let prime = ((r1 - r0) * 0.5 - (r - (r0 + r1) * 0.5).abs()).min(side);
    round(TWO).max(round(THREE)).max(round(FOUR)).max(prime)
}

/// How far the land is shaped here, and how much of it is plateau instead of chasm.
pub(crate) fn plateaus(p: Vec2, cell_size_m: f32) -> (f32, f32) {
    if p.length() > 760.0 {
        return (0.0, 1.0);
    }
    let d = edge(p);
    let lip = 4.5f32.max(cell_size_m * 1.45);
    // The far side is natural, so that the chasms of the Plains run into this one.
    let blend = 1.0 - smoothstep(MOAT_M - lip, MOAT_M + lip, -d);
    (blend, smoothstep(-lip, lip, d))
}

/// From the Oathgate: how far away, and in which direction.
pub(crate) fn polar(p: Vec2) -> (f32, f32) {
    let q = p - TWO.0;
    (q.length(), q.to_angle())
}

pub(crate) fn at(r: f32, a: f32) -> Vec2 {
    TWO.0 + Vec2::from_angle(a) * r
}

/// What people have made of the ground.
pub(crate) fn ground(p: Vec2) -> CityGround {
    if edge(p) < 3.0 {
        return CityGround::Outside;
    }
    let (r, a) = polar(p);
    if r < TWO.1 {
        return CityGround::Street;
    }
    for (c, size) in [THREE, FOUR] {
        let q = (p - c).abs();
        if (p - c).length() < size {
            let street = q.min_element() < 4.0 || q.length() < 18.0;
            return if street {
                CityGround::Street
            } else {
                CityGround::Yard
            };
        }
    }
    let street = ARCS.iter().any(|(at, half)| (r - at).abs() < *half)
        || RAYS
            .iter()
            .any(|(at, half)| (a - at).sin().abs() * r < *half)
        || p.distance(SPIRE) < SPIRE_PLACE_M
        || (456.0..468.0).contains(&r);
    if street {
        CityGround::Street
    } else {
        CityGround::Outside
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chasms_part_the_plateaus() {
        for (c, _) in [TWO, THREE, FOUR] {
            assert!(edge(c) > 100.0);
        }
        assert!(edge(SPIRE) > 60.0);
        for p in [
            (-13.0, -15.0),
            (-140.0, 145.0),
            (-250.0, -105.0),
            (-300.0, 20.0),
        ] {
            assert!(edge(Vec2::from(p)) < -8.0, "{p:?}");
        }
    }
}
