//! The ground of Akinah: ten great blocks of rock, like the petals of a flower, around a round place. Ten avenues lie
//! between them. What still stands on them is in `city::akinah`. After Dawnshard, where the city is said to be laid
//! out like that; sizes and all details are ours.

use std::f32::consts::{PI, TAU};

use glam::{DVec2, Vec2};

use crate::noise::{grad_noise2, hash2, smoothstep, u64_to_f32};

pub(crate) const CENTER: DVec2 = DVec2::new(419_060.0, 1_496_828.0);
pub(crate) const PETALS: usize = 10;
/// Where petals begin and end, and where they are widest.
pub(crate) const INNER_M: f32 = 118.0;
pub(crate) const OUTER_M: f32 = 500.0;
const WIDEST_M: f32 = 350.0;
/// Of the avenues between them.
const AVENUE_M: f32 = 17.0;
/// The petals above the avenues.
pub(crate) const HIGH_M: f32 = 8.0;
/// Stairs, worn to a ramp, lead up to a petal from the round place.
const RAMP_M: f32 = 34.0;
pub(crate) const RAMP_HALF_M: f32 = 5.0;

/// Direction of the middle of petal `k`.
pub(crate) fn axis(k: usize) -> Vec2 {
    Vec2::from_angle((k as f32 + 0.5) / PETALS as f32 * TAU)
}

/// Half the width of a petal at the distance `r` from the middle of the city.
pub(crate) fn half_width(r: f32) -> f32 {
    let straight = |r: f32| (PI / PETALS as f32).tan() * r - AVENUE_M * 0.5;
    if r < WIDEST_M {
        straight(r)
    } else {
        let t = (r - WIDEST_M) / (OUTER_M - WIDEST_M);
        straight(WIDEST_M) * (1.0 - t * t).max(0.0).sqrt()
    }
}

/// The petal nearest to `p`, with the place there: along its axis and across it.
pub(crate) fn on_petal(p: Vec2) -> (usize, Vec2) {
    let k = (p.to_angle().rem_euclid(TAU) / TAU * PETALS as f32) as usize % PETALS;
    let x = axis(k);
    (k, Vec2::new(p.dot(x), p.dot(x.perp())))
}

/// Distance to the edge of the nearest petal, negative on it.
pub(crate) fn edge(p: Vec2) -> f32 {
    let (_, q) = on_petal(p);
    let r = q.x.clamp(INNER_M, OUTER_M);
    let side = (q.y.abs() - half_width(r)) * 0.95;
    side.max(INNER_M - q.x).max(q.x - OUTER_M)
}

/// Height of the rock above the avenues, which are level but for crem and rubble. `cell_m` is the size of what is
/// asked for.
pub(crate) fn rise(p: Vec2, cell_m: f32) -> f32 {
    let r = p.length();
    if r > OUTER_M + 40.0 {
        return 0.0;
    }
    let (k, q) = on_petal(p);
    let at = p.as_dvec2();
    let rough = grad_noise2(0xA1A1, at / 31.0) * 5.0 + grad_noise2(0xA1A2, at / 9.0) * 2.0;
    let soft = 2.2 + cell_m * 0.7;
    let up = 1.0 - smoothstep(-soft, soft, edge(p) + rough.max(-4.0) + 1.5);
    let some = u64_to_f32(hash2(0xA1A3, k as i64, 0));
    let swell = grad_noise2(0xA1A4, at / 70.0) * 0.9;
    let mut high = up * (HIGH_M - 1.2 + 2.6 * some + swell);
    if q.y.abs() < RAMP_HALF_M + 1.5 && q.x < INNER_M + RAMP_M + 6.0 {
        let climb = smoothstep(INNER_M - 2.0, INNER_M + RAMP_M, q.x);
        let within = 1.0 - smoothstep(RAMP_HALF_M - 0.5, RAMP_HALF_M + 1.5, q.y.abs());
        high += (climb * (HIGH_M - 1.2 + 2.6 * some + swell) - high) * within;
    }
    // Storms have hardened crem in drifts along the avenues.
    let drift = (grad_noise2(0xA1A5, at / 23.0) + 0.25).max(0.0) * 1.1 * (1.0 - up);
    high + drift * smoothstep(60.0, 110.0, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_petals_stand_around_a_round_place() {
        for k in 0..PETALS {
            let x = axis(k);
            assert!(rise(x * 300.0, 1.0) > 5.0, "petal {k}");
            assert!(edge(x * 60.0) > 40.0);
            let between = Vec2::from_angle(k as f32 / PETALS as f32 * TAU);
            assert!(rise(between * 300.0, 1.0) < 1.6, "avenue {k}");
            // One can walk up to every petal.
            let mut before = rise(x * (INNER_M - 8.0), 1.0);
            for i in 0..60 {
                let z = rise(x * (INNER_M - 8.0 + i as f32), 1.0);
                assert!(
                    (z - before).abs() < 0.65,
                    "petal {k}: a step of {}",
                    z - before
                );
                before = z;
            }
            assert!(before > 5.0);
        }
    }
}
