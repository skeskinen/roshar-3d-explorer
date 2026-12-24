//! The Rift, the cleft that Rathalas is built into: a winding cut through a headland of rock, open to
//! the Sea of Spears in the west, whose walls go up in ledges. The terrain (`geology`) and the houses
//! (`city::rift`) share its shape.

use glam::{DVec2, Vec2};

use crate::noise::{grad_noise2, smoothstep};

pub(crate) const CENTER: DVec2 = DVec2::new(4_126_100.0, 1_270_300.0);
/// Steps from the floor to the rim. The top of the last one is the rim.
pub(crate) const STEPS: usize = 6;
/// Level of the Sea of Spears, which is a lake.
pub(crate) const LAKE_M: f32 = 64.0;
/// Of the headland above the lake.
pub(crate) const RIM_M: f32 = 86.0;
/// Where the cleft ends in the east, and where it meets the lake.
pub(crate) const HEAD_X: f32 = 560.0;
pub(crate) const MOUTH_X: f32 = -680.0;
/// Width of the rock face between two ledges, near by.
pub(crate) const FACE_M: f32 = 3.4;

/// Course of the floor.
pub(crate) fn line(x: f32) -> f32 {
    46.0 * (x / 235.0).sin() + 17.0 * (x / 104.0 + 1.1).sin()
}

pub(crate) fn point(x: f32) -> Vec2 {
    Vec2::new(x, line(x))
}

/// Half the width of the floor.
pub(crate) fn floor_half(x: f32) -> f32 {
    13.0 + 13.0 * smoothstep(-250.0, MOUTH_X, x) - 5.0 * smoothstep(300.0, HEAD_X, x)
}

/// From the line to the rim. `side` is 1 in the north and -1 in the south.
pub(crate) fn rim_half(x: f32, side: f32) -> f32 {
    let open = 1.0 - smoothstep(-620.0, HEAD_X, x);
    64.0 + 92.0 * open + 11.0 * (x / 131.0 + side * 1.3).sin() + 6.0 * (x / 57.0 - side * 2.0).sin()
}

pub(crate) fn floor_z(x: f32) -> f32 {
    LAKE_M + 2.6 + 26.0 * smoothstep(-300.0, HEAD_X, x)
}

pub(crate) fn rim_z(x: f32, side: f32) -> f32 {
    LAKE_M + RIM_M + 3.0 * (x / 210.0 + side).sin()
}

/// Distances from the line between which ledge `k` lies, `k` from 1 to below `STEPS`.
pub(crate) fn ledge(x: f32, side: f32, k: usize) -> (f32, f32) {
    let foot = floor_half(x);
    let step = (rim_half(x, side) - foot) / STEPS as f32;
    let from = foot + step * (k as f32 - 1.0);
    (from + FACE_M, from + step)
}

/// Place across the cleft, `at.x` along and `at.y` from the line.
fn across(p: Vec2) -> (f32, f32, f32) {
    let x = p.x.min(HEAD_X);
    let off = p - point(x);
    let side = if off.y < 0.0 { -1.0 } else { 1.0 };
    (x, side, off.length())
}

/// Whether `p` is on one of the rock faces, and not on a ledge or the floor.
pub(crate) fn on_face(p: Vec2) -> bool {
    let (x, side, d) = across(p);
    let foot = floor_half(x);
    let step = (rim_half(x, side) - foot) / STEPS as f32;
    let t = (d - foot) / step;
    t > 0.0 && t < STEPS as f32 && t.fract() * step < FACE_M + 0.4
}

/// Whether `p` is between the rims.
pub(crate) fn inside(p: Vec2) -> bool {
    let (x, side, d) = across(p);
    p.x > MOUTH_X - 160.0 && d < rim_half(x, side)
}

pub(crate) struct Cut {
    pub height: f32,
    /// Share of the headland and the cleft in the height, for smoothing.
    pub weight: f32,
    pub face: bool,
    pub floor: bool,
}

/// Height of the ground at `p` from the centre, where the land around is `base` high and the lake is
/// `shore_m` away.
pub(crate) fn cut(seed: u64, p: Vec2, cell_m: f32, base: f32, shore_m: f32) -> Option<Cut> {
    let near = 1.0 - smoothstep(24.0, 420.0, cell_m);
    if near <= 0.0 || p.x.abs() > 2_100.0 || p.y.abs() > 1_700.0 {
        return None;
    }
    let world = CENTER + p.as_dvec2();
    let noise = |salt: u64, size: f64| grad_noise2(seed ^ salt, world / size);
    // The headland falls steeply to the lake and gently to the land behind.
    let rough = noise(0x4A74_0021, 260.0) * 46.0 + noise(0x4A74_0022, 74.0) * 17.0;
    let cliff = (38.0 + rough * 0.4).max(cell_m * 1.6);
    let shore = smoothstep(3.0, 3.0 + cliff, shore_m);
    let far = (Vec2::new((p.x - 80.0).max(0.0) / 1.15, p.y).length() + rough).max(0.0);
    let hill = shore * (1.0 - smoothstep(330.0, 1_250.0, far)) * near;
    let (x, side, d) = across(p);
    let top = rim_z(x, side) + noise(0x4A74_0023, 140.0) * 3.0 * smoothstep(0.0, 160.0, d - 170.0);
    let mut height = base + (top - base).max(0.0) * hill;
    let mut out = Cut {
        height,
        weight: hill,
        face: hill > 0.04 && shore < 0.93,
        floor: false,
    };
    let rim = rim_half(x, side);
    if d < rim {
        let foot = floor_half(x);
        let step = (rim - foot) / STEPS as f32;
        let ragged = noise(0x4A74_0024, 9.0) * 0.9 * smoothstep(0.0, 6.0, d - foot);
        let t = ((d + ragged - foot) / step).clamp(0.0, STEPS as f32);
        let face = (FACE_M.max(cell_m * 1.5) / step).min(1.0);
        let k = t.floor();
        let up = ((t - k) / face).min(1.0);
        let share = (k + up).min(STEPS as f32) / STEPS as f32;
        let floor = floor_z(x);
        let low = floor + (height - floor) * share;
        height += (low.min(height) - height) * near;
        out.height = height;
        out.weight = hill.max(near);
        out.face = t > 0.0 && t < STEPS as f32 && up < 1.0;
        out.floor = t <= 0.0;
    }
    (out.weight > 0.001).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Height of ledge `k`; 0 is the floor and `STEPS` the rim.
    fn ledge_z(x: f32, side: f32, k: usize) -> f32 {
        let t = k as f32 / STEPS as f32;
        floor_z(x) * (1.0 - t) + rim_z(x, side) * t
    }

    #[test]
    fn ledges_climb_from_the_floor_to_the_rim() {
        for x in [-400.0f32, -100.0, 200.0] {
            for side in [-1.0f32, 1.0] {
                for k in 1..STEPS {
                    let (from, to) = ledge(x, side, k);
                    assert!(to - from > 5.0, "ledge {k} at {x} is {} wide", to - from);
                    let p = point(x) + Vec2::new(0.0, side * (from + to) * 0.5);
                    let ground = cut(7, p, 1.0, 90.0, 400.0).unwrap();
                    let want = ledge_z(x, side, k);
                    assert!((ground.height - want).abs() < 2.0, "ledge {k} at {x}");
                    assert!(!on_face(p) && inside(p));
                }
            }
        }
    }
}
