//! The ground of the Shallow Crypts: a low shelf of rock over a harbour, with lanes cut a man's height into it.
//! They start level with the quay and run inland across the storms, which pass over them. The houses along them,
//! of which little more than the vaults shows above the rock, are in `city::crypts`.

use glam::{DVec2, Vec2};

use crate::noise::{fbm2, hash2, smoothstep, u64_to_f32};

pub(crate) const CENTER: DVec2 = DVec2::new(4_388_550.0, 443_600.0);
/// The edge of the quay and the edge of the shelf, both along `y`, and how far they reach to both sides.
pub(crate) const QUAY_Y: f32 = -62.0;
pub(crate) const SHELF_Y: f32 = -18.0;
pub(crate) const SIDES: [f32; 2] = [-296.0, 468.0];
pub(crate) const QUAY_Z: f32 = 4.4;
/// Of the lanes below the shelf.
pub(crate) const DEPTH_M: f32 = 3.2;
/// Between two lanes. The one with the number 0 is the main street.
const PITCH_M: f32 = 34.0;
const MAIN_X: f32 = 60.0;
pub(crate) const LANES: std::ops::RangeInclusive<i32> = -9..=11;
/// The lanes that join them, by how far inland.
pub(crate) const JOINTS: [f32; 4] = [88.0, 192.0, 288.0, 372.0];
/// The yard where people are sold: its middle and half its size.
pub(crate) const YARD: (Vec2, Vec2) = (Vec2::new(MAIN_X, 142.0), Vec2::new(36.0, 25.0));
/// Lanes climb to the land over this length at their ends.
const RAMP_M: f32 = 40.0;
/// Rock is cut away this far behind the fronts of the houses.
pub(crate) const SET_M: f32 = 1.6;
/// The mole that keeps the waves of the storms out, with half its width.
pub(crate) const MOLE: [Vec2; 5] = [
    Vec2::new(452.0, -60.0),
    Vec2::new(476.0, -170.0),
    Vec2::new(458.0, -290.0),
    Vec2::new(392.0, -390.0),
    Vec2::new(300.0, -440.0),
];
pub(crate) const MOLE_HALF_M: f32 = 8.0;
pub(crate) const MOLE_Z: f32 = 5.2;
const REACH_M: f32 = 1_100.0;

fn sway(y: f32) -> f32 {
    13.0 * (y / 150.0 + 0.8).sin() + 4.0 * (y / 47.0).sin()
}

fn heave(x: f32) -> f32 {
    7.0 * (x / 85.0).sin()
}

/// Place on lane `k`, `y` inland.
pub(crate) fn lane(k: i32, y: f32) -> Vec2 {
    Vec2::new(MAIN_X + k as f32 * PITCH_M - sway(y) + sway(SHELF_Y), y)
}

/// Place on the joint that lies `v` inland.
pub(crate) fn joint(v: f32, x: f32) -> Vec2 {
    Vec2::new(x, v - heave(x))
}

pub(crate) fn lane_half(k: i32) -> f32 {
    if k == 0 { 6.0 } else { 3.1 }
}

pub(crate) const JOINT_HALF_M: f32 = 2.6;

/// How far inland lane `k` is level with the others; its ramp follows.
pub(crate) fn lane_end(k: i32) -> f32 {
    if k == 0 {
        return 500.0;
    }
    let off = (k as f32 - 1.0) / 10.5;
    let some = u64_to_f32(hash2(0x5C47_0101, k as i64, 0));
    455.0 - 190.0 * off * off - 70.0 * some
}

/// The outermost lanes that a joint reaches.
pub(crate) fn joined(v: f32) -> (i32, i32) {
    let reached = |k: &i32| lane_end(*k) > v + 14.0;
    let on = || LANES.filter(reached);
    (on().min().unwrap_or(0), on().max().unwrap_or(0))
}

/// Distance to the nearest lane, less than 0 on one, and how deep that is as a share of the full depth.
fn nearest(p: Vec2) -> (f32, f32) {
    let u = (p.x + sway(p.y) - sway(SHELF_Y) - MAIN_X) / PITCH_M;
    let mut best = (99.0f32, 0.0f32);
    let mut take = |d: f32, deep: f32| {
        if d < best.0 {
            best = (d, deep);
        }
    };
    let k = u.round() as i32;
    if LANES.contains(&k) {
        let over = p.y - lane_end(k) - RAMP_M;
        let side = (u - k as f32).abs() * PITCH_M - lane_half(k);
        take(side.max(over), 1.0 - smoothstep(-RAMP_M, 0.0, over));
    }
    for v in JOINTS {
        let (lo, hi) = joined(v);
        let past = (lane(lo, v).x - p.x).max(p.x - lane(hi, v).x);
        take(((p.y + heave(p.x) - v).abs() - JOINT_HALF_M).max(past), 1.0);
    }
    let q = (p - YARD.0).abs() - YARD.1;
    take(q.x.max(q.y), 1.0);
    (best.0, best.1)
}

/// Distance to where people walk below the shelf, negative there.
pub(crate) fn street(p: Vec2) -> f32 {
    nearest(p).0.min(p.y - SHELF_Y)
}

/// Whether the rock of the shelf stands at `p`, or nothing of the town.
pub(crate) fn rock(p: Vec2) -> bool {
    street(p) > SET_M || p.y < QUAY_Y || p.x < SIDES[0] || p.x > SIDES[1]
}

/// Height of the shelf.
pub(crate) fn shelf(p: Vec2) -> f32 {
    QUAY_Z + DEPTH_M + 0.009 * (p.y - SHELF_Y).max(0.0)
}

/// Distance to the edge of the shelf on its land sides, less than 0 on it.
fn off_shelf(p: Vec2) -> f32 {
    let across = (p.x - (SIDES[0] + SIDES[1]) * 0.5) / 400.0;
    let north = 530.0 - 150.0 * across * across;
    let side = (SIDES[0] - p.x).max(p.x - SIDES[1]);
    side.max(p.y - north)
}

pub(crate) fn along_mole(p: Vec2) -> f32 {
    (MOLE.windows(2))
        .map(|w| {
            let d = w[1] - w[0];
            let t = ((p - w[0]).dot(d) / d.length_squared()).clamp(0.0, 1.0);
            p.distance(w[0] + d * t)
        })
        .fold(f32::MAX, f32::min)
}

pub(crate) struct Shelf {
    pub height: f32,
    pub weight: f32,
}

/// Height of the ground at `p` from the centre, where the land around is `base` high.
pub(crate) fn town(seed: u64, p: Vec2, cell_m: f32, base: f32) -> Option<Shelf> {
    if p.length() > REACH_M {
        return None;
    }
    let near = 1.0 - smoothstep(6.0, 11.0, cell_m.max(1.0).log2());
    if near <= 0.0 {
        return None;
    }
    let steep = |m: f32| m.max(cell_m * 1.4);
    let rough = |size: f64, salt: u64| fbm2(seed ^ salt, p.as_dvec2() / size, 3, 2.0, 0.5);

    // The sea, deep enough for ships within the mole.
    let harbour = (p - Vec2::new(90.0, -250.0)).abs() - Vec2::new(300.0, 170.0);
    let out = harbour.max(Vec2::ZERO).length();
    let water = 1.0 - smoothstep(0.0, 260.0, out);
    let mut height = base;
    let mut weight = 0.0f32;
    if p.y < 0.0 {
        let bed = base.min(-7.5 + 0.8 * rough(60.0, 0x5C47_0002));
        height += (bed - height) * water;
        weight = weight.max(water);
    }

    // The bank of rock on the side the storms come from, and the shelf in its lee.
    let bank = Vec2::new(
        (p.x - 520.0).abs() / 46.0,
        ((p.y - 190.0).abs() - 190.0).max(0.0) / 90.0,
    );
    let bank = 1.0 - smoothstep(0.25, 1.0, bank.length());
    let land = smoothstep(0.0, 0.12, bank);
    if bank > 0.0 {
        let crest = QUAY_Z + (9.0 + 3.5 * rough(38.0, 0x5C47_0003)) * bank;
        height += (height.max(crest) - height) * land;
        weight = weight.max(land);
    }
    let off = off_shelf(p) + 9.0 * rough(70.0, 0x5C47_0004);
    let on = 1.0 - smoothstep(0.0, 120.0, off);
    if p.y > QUAY_Y - steep(3.0) && on > 0.0 {
        let (d, deep) = nearest(p);
        let wall = smoothstep(0.0, steep(1.2), d - SET_M);
        let up = shelf(p) + 0.35 * rough(23.0, 0x5C47_0005);
        let cut = QUAY_Z + (shelf(p) - QUAY_Z - DEPTH_M) + DEPTH_M * (1.0 - deep);
        let inland = cut + (up - cut) * wall;
        let face = smoothstep(0.0, steep(1.2), p.y - SHELF_Y - SET_M);
        let ground = QUAY_Z + (inland - QUAY_Z) * face;
        let shore = smoothstep(QUAY_Y - steep(3.0), QUAY_Y, p.y);
        let on = on * shore;
        // Never a dam into the water: the shelf ends in a low bluff there.
        let on = if height < 0.0 {
            1.0 - smoothstep(0.0, 26.0 + 94.0 * (1.0 - shore), off)
        } else {
            on
        };
        height += (ground - height) * on * shore;
        weight = weight.max(on * shore);
    }

    let d = along_mole(p);
    let mole = 1.0
        - smoothstep(
            0.0,
            steep(11.0),
            d - MOLE_HALF_M + 1.6 * rough(9.0, 0x5C47_0006),
        );
    if mole > 0.0 && p.y < SHELF_Y {
        height = height.max(height + (MOLE_Z - height) * mole);
        weight = weight.max(mole);
    }
    Some(Shelf {
        height: base + (height - base) * near,
        weight: weight * near,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lanes_lead_from_the_quay_up_to_the_land() {
        let z = |p: Vec2| town(1, p, 1.0, 3.0).unwrap().height;
        assert!((z(Vec2::new(80.0, -40.0)) - QUAY_Z).abs() < 0.05);
        assert!(z(Vec2::new(80.0, -84.0)) < -5.0, "water at the quay");
        for k in LANES {
            let last = lane_end(k) + RAMP_M + 6.0;
            let mut before = QUAY_Z;
            for y in -40..last as i32 {
                let h = z(lane(k, y as f32));
                assert!(
                    (h - before).abs() < 0.22,
                    "lane {k} at {y}: {before} to {h}"
                );
                before = h;
            }
            assert!(z(lane(k, 60.0) + Vec2::X * 15.0) > z(lane(k, 60.0)) + 2.4);
        }
        for v in JOINTS {
            let (lo, hi) = joined(v);
            assert!(lo < -1 && hi > 2, "{v}: {lo} to {hi}");
            for k in lo..hi {
                let p = joint(v, (lane(k, v).x + lane(k + 1, v).x) * 0.5);
                assert!(street(p) < -2.0 && !rock(p));
            }
        }
        // Dry along the mole.
        for w in MOLE.windows(2) {
            assert!(z(w[0].midpoint(w[1])) > 4.5);
        }
    }
}
