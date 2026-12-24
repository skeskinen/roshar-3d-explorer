//! The ground of Kharbranth: a wedge cut into a mountain at the sea, wide at the harbour and narrow at
//! the Conclave. Its floor goes up in terraces, one row of houses on each, and a cart road winds up in
//! switchbacks. The houses are in `city::kharbranth`.

use glam::{DVec2, Vec2};
use roshar_pack::Ground;

use crate::noise::{grad_noise2, ridged_fbm2, smoothstep, splitmix64};

pub(crate) const CENTER: DVec2 = DVec2::new(3_083_650.0, 839_800.0);
/// Up the hill, and to the right of that.
const UP: Vec2 = Vec2::new(0.5, 0.866_025_4);
const RIGHT: Vec2 = Vec2::new(0.866_025_4, -0.5);

/// Level coordinate of the edge of the quay, of the foot of the terraces and of their top.
pub(crate) const QUAY_U: f32 = -132.0;
pub(crate) const FOOT_U: f32 = -92.0;
pub(crate) const TERRACES: usize = 42;
pub(crate) const DEPTH_M: f32 = 17.0;
pub(crate) const RISE_M: f32 = 5.4;
pub(crate) const TOP_U: f32 = FOOT_U + TERRACES as f32 * DEPTH_M;
/// The court of the Conclave ends at the cliff behind.
pub(crate) const BACK_U: f32 = TOP_U + 165.0;
pub(crate) const QUAY_Z: f32 = 3.6;
/// Width of the rock face behind a terrace, near by.
pub(crate) const FACE_M: f32 = 1.9;
/// Of the winding road.
pub(crate) const ROAD_HALF_M: f32 = 4.4;
/// Terraces that one leg of it climbs.
const LEG: usize = 3;

/// Up the hill and across it, from metres east and north. Rows of houses bend around the harbour, so
/// what lies on one level has the same first coordinate.
pub(crate) fn level(p: Vec2) -> (f32, f32) {
    let t = p.dot(RIGHT);
    (p.dot(UP) + bow(t), t)
}

fn bow(t: f32) -> f32 {
    t * t * 3.2e-4
}

pub(crate) fn place(u: f32, t: f32) -> Vec2 {
    UP * (u - bow(t)) + RIGHT * t
}

/// Half the width between the cliffs.
pub(crate) fn half_width(u: f32) -> f32 {
    let up = ((u - QUAY_U) / (TOP_U - QUAY_U)).clamp(0.0, 1.0);
    let bay = (QUAY_U - u).max(0.0) * 0.12;
    // The rock closes in on the Conclave.
    let close = smoothstep(TOP_U + 88.0, TOP_U + 116.0, u);
    415.0 - 290.0 * up + bay - 27.0 * close
}

/// Height of terrace `k`; `TERRACES` is the court of the Conclave.
pub(crate) fn terrace_z(k: usize) -> f32 {
    QUAY_Z + RISE_M * (k as f32 + 1.0)
}

/// The incline without its steps, on the height of a terrace in the middle of it.
fn incline(u: f32) -> f32 {
    QUAY_Z + RISE_M * ((u - FOOT_U) / DEPTH_M + 0.5)
}

/// Bends of the road, from the quay to the Conclave.
pub(crate) fn bend(i: usize) -> Vec2 {
    let u = (FOOT_U - 8.5 + (i * LEG) as f32 * DEPTH_M).min(TOP_U + 8.5);
    let wide = (half_width(u) - 62.0).clamp(24.0, 150.0);
    let side = if i.is_multiple_of(2) { -1.0 } else { 1.0 };
    Vec2::new(u, side * wide)
}

pub(crate) const BENDS: usize = TERRACES / LEG + 2;

/// Distance to the road and how far up the hill it is there.
pub(crate) fn road(u: f32, t: f32) -> (f32, f32) {
    let p = Vec2::new(u, t);
    let mut best = (f32::MAX, 0.0);
    // Only the legs that pass at this height.
    let i = (((u - FOOT_U) / (LEG as f32 * DEPTH_M)).floor().max(0.0) as usize).min(BENDS - 2);
    for i in i.saturating_sub(1)..(i + 2).min(BENDS - 1) {
        let (a, b) = (bend(i), bend(i + 1));
        let d = b - a;
        let at = a + d * ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0);
        let off = p.distance(at);
        if off < best.0 {
            best = (off, at.x);
        }
    }
    best
}

/// Whether `p` is on one of the rock faces, and not on a terrace, the road or the quay.
pub(crate) fn on_face(p: Vec2) -> bool {
    let (u, t) = level(p);
    if t.abs() > half_width(u) {
        return true;
    }
    let k = (u - FOOT_U) / DEPTH_M;
    let step = k.fract() * DEPTH_M > DEPTH_M - FACE_M - 0.3;
    (0.0..TERRACES as f32).contains(&k) && step && road(u, t).0 > ROAD_HALF_M
        || (FOOT_U - FACE_M..FOOT_U).contains(&u) && road(u, t).0 > ROAD_HALF_M
}

pub(crate) struct Slope {
    pub height: f32,
    /// Share of all this in the height.
    pub weight: f32,
    pub cliff: Option<Ground>,
    pub sheltered: f32,
}

/// Height of the ground at `p` from the centre, where the land around is `base` high.
pub(crate) fn slope(seed: u64, p: Vec2, cell_m: f32, base: f32) -> Option<Slope> {
    let r = p.length();
    if r > 2_300.0 {
        return None;
    }
    let near = 1.0 - smoothstep(6.0, 11.0, cell_m.max(1.0).log2());
    let weight = (1.0 - smoothstep(1_350.0, 2_280.0, r)) * near;
    if weight <= 0.001 {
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
    let (u, t) = level(p);

    // Floor of the wedge: the bay, the quay, the terraces, the court.
    let steps = (u - FOOT_U) / DEPTH_M;
    let face = (FACE_M.max(cell_m * 1.4) / DEPTH_M).min(1.0);
    let k = steps.floor();
    // The face lies at the back of the terrace below it.
    let up = ((steps - k - 1.0 + face) / face).clamp(0.0, 1.0);
    let stepped = (k + up + 1.0).clamp(0.0, TERRACES as f32 + 1.0);
    let mut floor = QUAY_Z + RISE_M * stepped;
    let (off, at) = road(u, t);
    let on_road = 1.0 - smoothstep(ROAD_HALF_M, ROAD_HALF_M + 1.6 + cell_m, off);
    let way = incline(at).clamp(QUAY_Z, terrace_z(TERRACES));
    floor += (way - floor) * on_road * (1.0 - smoothstep(8.0, 24.0, cell_m));
    // Rock shows between the terraces.
    let brink = cell_m < 4.0 && up > 0.0 && up < 1.0 && off > ROAD_HALF_M && steps > -1.0;
    let bay = 1.0 - smoothstep(QUAY_U - 5.0 - cell_m, QUAY_U, u);
    floor += (-11.0 - floor) * bay;

    // The cliffs beside it and behind it, and the mountain that they belong to.
    let (mid, small) = (noise(0x4B41_0021, 170.0), noise(0x4B41_0022, 47.0));
    let fine = noise(0x4B41_0023, 14.0);
    let rough = mid * 26.0 + small * 9.0;
    let side = t.abs() - half_width(u) - rough * 0.35 * smoothstep(0.0, 30.0, t.abs() - 60.0);
    let out = side.max(u - BACK_U + rough * 0.3);
    // Rocks along the foot of the cliffs, so that they do not stand in the water.
    let shoal = smoothstep(-26.0 - cell_m, -6.0, out) * bay;
    floor += (3.4 + fine * 1.5 - floor) * shoal;
    // Buttresses and gullies.
    let ribs = (small * 15.0 + fine * 5.0 + mid * 16.0) * smoothstep(3.0, 26.0, out);
    let out = out + ribs;
    let crag = (ridged_fbm2(seed ^ 0x4B41_B001, world * (1.0 / 240.0), 3, 2.05, 0.5) - 0.35)
        * 70.0
        * (1.0 - smoothstep(60.0, 160.0, cell_m));
    // Lower towards the open sea.
    let sea = smoothstep(-1_050.0, 150.0, u);
    let rim = (105.0 + 205.0 * sea + crag * (0.4 + 0.6 * sea)).max(floor + 34.0);
    let soft = (cell_m * 0.4).min(30.0);
    // Two steep rises with a shoulder between them.
    let rise = smoothstep(0.0, 26.0 + soft, out) * 0.52 + smoothstep(38.0, 96.0 + soft, out) * 0.48;
    let fall = smoothstep(330.0, 1_500.0, out);
    let mountain = rim + (base - rim) * fall;
    let mut height = floor + (mountain - floor) * rise;
    // Level layers of harder and softer rock stand out of them.
    let steep = smoothstep(0.02, 0.12, rise) * (1.0 - fall);
    let layer = |height: f32, size: f32| {
        let s = (height + mid * 26.0 + small * 6.0) / size;
        let up = smoothstep(0.30, 0.78, s.fract()) - s.fract();
        up * size * steep * (1.0 - smoothstep(size * 0.35, size * 0.9, cell_m))
    };
    height += layer(height, 37.0) * (0.45 + 0.6 * mid).clamp(0.0, 0.8);
    height += layer(height, 11.0) * (0.35 - 0.7 * small).clamp(0.0, 0.6);
    let band = ((height + mid * 14.0) / 17.0).floor();
    let rock = match splitmix64(seed ^ band as i64 as u64) % 5 {
        0 | 1 => Ground::HighlandRock,
        2 => Ground::Shale,
        _ => Ground::Cremstone,
    };
    Some(Slope {
        height: base + (height - base) * weight,
        weight,
        cliff: (rise > 0.03 && fall < 0.35 || shoal > 0.3 || brink).then_some(rock),
        sheltered: 1.0 - rise,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terraces_climb_from_the_quay_to_the_conclave() {
        for k in 0..TERRACES {
            let u = FOOT_U + (k as f32 + 0.4) * DEPTH_M;
            for t in [-0.7f32, -0.3, 0.1, 0.6].map(|s| s * half_width(u)) {
                if road(u, t).0 < ROAD_HALF_M + 4.0 {
                    continue;
                }
                let p = place(u, t);
                let ground = slope(7, p, 1.0, 40.0).unwrap();
                assert!((ground.height - terrace_z(k)).abs() < 0.05, "terrace {k}");
                assert!(!on_face(p) && ground.cliff.is_none());
                let (v, s) = level(p);
                assert!((u - v).abs() < 0.01 && (t - s).abs() < 0.01);
            }
        }
    }

    #[test]
    fn carts_can_drive_up_the_road() {
        for i in 0..BENDS - 1 {
            let (a, b) = (bend(i), bend(i + 1));
            let height = |q: Vec2| slope(7, place(q.x, q.y), 1.0, 40.0).unwrap().height;
            let mut last = height(a);
            let n = (a.distance(b) / 2.0) as usize;
            for j in 1..=n {
                let z = height(a.lerp(b, j as f32 / n as f32));
                assert!((z - last).abs() < 0.9, "leg {i}: {last} to {z}");
                last = z;
            }
        }
    }
}
