//! The shape of Shadesmar, the Cognitive Realm around Roshar. Land here is a sea of glass beads there,
//! and seas, lakes and rivers are obsidian ground. The hills of that ground are our own; the books only
//! say that it is dark, glassy and rises out of the beads.
//!
//! It is the same terrain under another function: nothing is stored. The renderer applies the function
//! in its vertex shader, which `wgsl` writes from the numbers here, and the camera stands on `ground_z`.

use std::fmt::Write;

use glam::{DVec2, Vec2};
use roshar_pack::{WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack};

use crate::geology::{self, GeoSample};

/// The beads lie at height zero; no obsidian is higher than this.
pub const TOP_M: f32 = 480.0;
/// Height of the obsidian at the edge of our map and all around it.
pub const OUTSIDE_M: f32 = 40.0;
/// Lowest obsidian, that of rivers and coasts.
const BANK_M: f32 = 9.0;
/// Over this depth of the physical sea, the hills reach their full height.
const FULL_DEPTH_M: f32 = 18.0;
const BORDER_KM: f32 = 60.0;

/// One set of ridges: `1 - |sin|`, bent by a slower wave.
struct Ridge {
    /// Radians per kilometre.
    k: [f32; 2],
    phase: f32,
    bend: f32,
    by: [f32; 2],
}

const RIDGES: [Ridge; 3] = [
    Ridge {
        k: [0.026, 0.021],
        phase: 0.7,
        bend: 1.3,
        by: [0.021, -0.034],
    },
    Ridge {
        k: [-0.038, 0.052],
        phase: 2.1,
        bend: 1.1,
        by: [0.047, 0.029],
    },
    Ridge {
        k: [0.171, 0.093],
        phase: 4.4,
        bend: 0.9,
        by: [-0.112, 0.154],
    },
];

/// Smaller ridges. Turns per 4096 m in x and y, so that they fit the renderer's wrapped
/// coordinates, the waves that bend them in radians per kilometre, and their height in metres.
const RIPPLES: [([f32; 2], [f32; 2], f32); 4] = [
    ([3.0, 2.0], [-0.73, 1.07], 22.0),
    ([-5.0, 9.0], [1.31, 0.47], 9.0),
    ([17.0, -11.0], [1.13, 2.29], 3.0),
    ([37.0, 29.0], [-2.87, 1.93], 1.0),
];
/// By how many radians.
const RIPPLE_BEND: f32 = 2.2;
const HEIGHTS: [f32; 3] = [260.0, 120.0, 45.0];

fn ridge(p: Vec2, r: &Ridge) -> f32 {
    let bend = r.bend * p.dot(Vec2::from(r.by)).sin();
    1.0 - (p.dot(Vec2::from(r.k)) + r.phase + bend).sin().abs()
}

fn smoothstep(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Height of the obsidian at a world position, under a sea of `depth` metres.
fn obsidian(xy: DVec2, depth: f32) -> f32 {
    let km = (xy / 1000.0).as_vec2();
    let local = xy.rem_euclid(DVec2::splat(4096.0)).as_vec2();
    let [a, b, c] = RIDGES.each_ref().map(|r| ridge(km, r));
    let mut hills = HEIGHTS[0] * a * a * b + HEIGHTS[1] * b * b * c + HEIGHTS[2] * c * c;
    for (turns, by, height) in RIPPLES {
        let turn = std::f32::consts::TAU / 4096.0;
        let bend = RIPPLE_BEND * km.dot(Vec2::from(by)).sin();
        hills += height * (1.0 - (local.dot(Vec2::from(turns)) * turn + bend).sin().abs());
    }
    let size = Vec2::new(WORLD_WIDTH_M as f32, WORLD_HEIGHT_M as f32) / 1000.0;
    let inside = km.min(size - km).min_element();
    let z = BANK_M + hills * smoothstep(0.0, FULL_DEPTH_M, depth);
    OUTSIDE_M + (z - OUTSIDE_M) * smoothstep(0.0, BORDER_KM, inside)
}

/// Obsidian or beads directly below a camera in Shadesmar.
pub fn ground_z(world: &WorldPack, xy: DVec2) -> f64 {
    let size = DVec2::new(WORLD_WIDTH_M, WORLD_HEIGHT_M);
    if xy.min_element() < 0.0 || (size - xy).min_element() < 0.0 {
        return OUTSIDE_M as f64;
    }
    ground_of(&geology::geo_sample(world, xy), xy) as f64
}

/// The same where the physical ground is already known.
pub(crate) fn ground_of(geo: &GeoSample, xy: DVec2) -> f32 {
    let solid = smoothstep(-1.0, 8.0, geo.shore_sdf_m);
    if solid <= 0.0 {
        return 0.0;
    }
    obsidian(xy, -geo.height) * solid
}

/// Ground below a camera that has gone `share` (0..1) of the way into Shadesmar. The change starts
/// below the camera and spreads, so it is done there long before the end. In step with `realm_at` in
/// the renderer's common.wgsl.
pub fn ground_between(world: &WorldPack, xy: DVec2, share: f32) -> f64 {
    let below = (share as f64 * 5.0).clamp(0.0, 1.0);
    let physical = |share: f64| share * crate::camera_ground_z(world, xy);
    let there = |share: f64| share * ground_z(world, xy);
    match below {
        0.0 => physical(1.0),
        1.0 => there(1.0),
        _ => physical(1.0 - below) + there(below),
    }
}

/// The same functions for the terrain shader. `shore` is what tiles store: distance to the shore in
/// metres, positive in water, and in `w` the depth of the sea.
pub fn wgsl() -> String {
    let mut s = String::from("fn shade_ridge(v: f32) -> f32 {\n    return 1.0 - abs(sin(v));\n}\n");
    s += "fn obsidian_height(km: vec2<f32>, local: vec2<f32>, depth: f32) -> f32 {\n";
    for (name, r) in ["a", "b", "c"].iter().zip(&RIDGES) {
        let ([x, y], [bx, by]) = (r.k, r.by);
        writeln!(
            s,
            "    let {name} = shade_ridge(dot(km, vec2<f32>({x:?}, {y:?})) + {:?} \
             + {:?} * sin(dot(km, vec2<f32>({bx:?}, {by:?}))));",
            r.phase, r.bend
        )
        .unwrap();
    }
    let [ha, hb, hc] = HEIGHTS;
    writeln!(
        s,
        "    var hills = {ha:?} * a * a * b + {hb:?} * b * b * c + {hc:?} * c * c;"
    )
    .unwrap();
    for ([x, y], [bx, by], height) in RIPPLES {
        let turn = std::f32::consts::TAU / 4096.0;
        writeln!(
            s,
            "    hills += {height:?} * shade_ridge(dot(local, vec2<f32>({x:?}, {y:?})) * {turn:?} \
             + {RIPPLE_BEND:?} * sin(dot(km, vec2<f32>({bx:?}, {by:?}))));"
        )
        .unwrap();
    }
    let (w, h) = (WORLD_WIDTH_M / 1000.0, WORLD_HEIGHT_M / 1000.0);
    writeln!(
        s,
        "    let edge = min(km, vec2<f32>({w:?}, {h:?}) - km);
    let z = {BANK_M:?} + hills * smoothstep(0.0, {FULL_DEPTH_M:?}, depth);
    return mix({OUTSIDE_M:?}, z, smoothstep(0.0, {BORDER_KM:?}, min(edge.x, edge.y)));
}}
fn shade_height(km: vec2<f32>, local: vec2<f32>, shore: vec4<f32>) -> f32 {{
    return obsidian_height(km, local, shore.w) * smoothstep(-1.0, 8.0, shore.x);
}}"
    )
    .unwrap();
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsidian_stays_within_its_bounds_and_has_no_steps() {
        let mut last: Option<f32> = None;
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for i in 0..200_000 {
            let p = DVec2::new(1_200_000.0 + i as f64 * 2.0, 2_000_000.0 + i as f64 * 1.3);
            let z = obsidian(p, 100.0);
            (low, high) = (low.min(z), high.max(z));
            if let Some(last) = last {
                assert!((z - last).abs() < 2.4, "step at {p}");
            }
            last = Some(z);
        }
        assert!(
            low >= BANK_M && high < TOP_M && high > 150.0,
            "{low} {high}"
        );
        assert!((obsidian(DVec2::new(0.0, 1e6), 100.0) - OUTSIDE_M).abs() < 0.1);
        assert!((obsidian(DVec2::new(1e6, 1e6), 0.0) - BANK_M).abs() < 0.1);
    }
}
