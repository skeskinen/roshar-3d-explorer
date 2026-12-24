//! The hill of bare rock under the monastery in Shinovar, where stone lies under the open sky as nowhere else in that
//! country. Two ramps of earth lead up, for farmers do not walk on stone. What stands on it is in `city::shin`.

use glam::{DVec2, Vec2};

use crate::noise::{grad_noise2, smoothstep};

pub(crate) const CENTER: DVec2 = DVec2::new(1_011_712.0, 1_773_568.0);
/// Level on top as far as this, and gone at the other distance.
pub(crate) const TOP_M: f32 = 96.0;
pub(crate) const FOOT_M: f32 = 235.0;
const HIGH_M: f32 = 27.0;
/// Height of a ledge.
const LEDGE_M: f32 = 6.5;
/// Which way the roads leave.
pub(crate) const WAYS: [Vec2; 2] = [Vec2::new(0.316, -0.949), Vec2::new(0.0, 1.0)];
pub(crate) const WAY_HALF_M: f32 = 6.0;

/// Distance to the middle of the nearest ramp.
pub(crate) fn way(p: Vec2) -> f32 {
    let off = |d: Vec2| {
        let along = p.dot(d).max(0.0);
        p.distance(d * along)
    };
    WAYS.map(off).into_iter().fold(f32::MAX, f32::min)
}

/// How much higher the hill is than the land around it, and whether its rock is bare there.
pub(crate) fn rise(p: Vec2, cell_m: f32) -> (f32, bool) {
    let r = p.length();
    if r > FOOT_M + 45.0 {
        return (0.0, false);
    }
    let at = p.as_dvec2();
    let wide = grad_noise2(0x5B01, at / 88.0);
    let fine = grad_noise2(0x5B02, at / 19.0) + 0.5 * grad_noise2(0x5B03, at / 7.0);
    // Only the slopes are uneven.
    let slope = smoothstep(TOP_M, TOP_M + 30.0, r);
    let d = r + (wide * 46.0 + fine * 7.0) * slope;
    let up = 1.0 - smoothstep(TOP_M - 14.0, FOOT_M - 20.0, d);
    // Ledges, as far as the ground is fine enough to show them.
    let shown = 1.0 - smoothstep(4.0, 16.0, cell_m);
    let t = up * HIGH_M / LEDGE_M;
    let stepped = (t.floor() + smoothstep(0.62, 1.0, t.fract())) * LEDGE_M;
    let mut high = up * HIGH_M;
    high += (stepped.min(HIGH_M) - high) * shown * 0.85;
    let bare = up > 0.02 && (t.fract() > 0.42 || r < TOP_M);
    // The ramps cut and fill.
    let ramp = HIGH_M * (1.0 - ((r - 88.0) / (FOOT_M + 10.0 - 88.0)).clamp(0.0, 1.0));
    let on_way = 1.0 - smoothstep(WAY_HALF_M + 1.5, WAY_HALF_M + 9.0 + cell_m, way(p));
    high += (ramp - high) * on_way;
    (high, bare && on_way < 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carts_get_up_the_hill() {
        for d in WAYS {
            let mut last = rise(Vec2::ZERO, 0.5).0;
            assert!(last > 25.0);
            for r in 0..280 {
                let z = rise(d * r as f32, 0.5).0;
                assert!((last - z).abs() < 0.3, "{} at {r}", last - z);
                last = z;
            }
            assert_eq!(last, 0.0);
        }
    }
}
