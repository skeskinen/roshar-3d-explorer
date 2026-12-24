//! The mountain that Urithiru stands against: a level shelf high over a valley, open to the west, and
//! behind the tower two ridges with a cleft between them, through which its great window looks east.
//! The tower itself is in `tower`.

use glam::{DVec2, Vec2};
use roshar_pack::Ground;

use crate::noise::{grad_noise2, hash2, ridged_fbm2, smoothstep};

pub(crate) const CENTER: DVec2 = DVec2::new(2_420_736.0, 1_257_472.0);
/// Height of the plaza.
pub(crate) const PLAZA_M: f32 = 4_000.0;
/// The plaza is a street of this half width, round at its western end.
pub(crate) const PLAZA_HALF_M: f32 = 350.0;
pub(crate) const PLAZA_END_X: f32 = -960.0;
/// Round the lowest tier and its buttresses.
const TOWER_C: Vec2 = Vec2::new(-95.0, 0.0);
const TOWER_R: f32 = 478.0;
/// From the shelf down to the valley.
const DROP_M: f32 = 430.0;

/// Crests over the plaza as (x, |y|, height): one along the cleft to the east, one to the side.
const CRESTS: [&[(f32, f32, f32)]; 2] = [
    &[
        (-10.0, 175.0, 640.0),
        (130.0, 255.0, 575.0),
        (420.0, 450.0, 390.0),
        (820.0, 700.0, 150.0),
        (1_400.0, 960.0, -120.0),
    ],
    &[
        (-10.0, 175.0, 640.0),
        (40.0, 430.0, 500.0),
        (10.0, 800.0, 250.0),
        (90.0, 1_300.0, -40.0),
    ],
];

/// Distance to the edge of the shelf, negative on it.
pub(crate) fn shelf(p: Vec2) -> f32 {
    let along = p.x.clamp(PLAZA_END_X, -300.0);
    let plaza = p.distance(Vec2::new(along, 0.0)) - PLAZA_HALF_M;
    plaza.min(p.distance(TOWER_C) - TOWER_R)
}

pub(crate) struct Mountain {
    pub height: f32,
    /// Share of the shelf, its cliffs and the ridges in the height.
    pub weight: f32,
    pub shelf: bool,
    /// Of the cliffs and ridges.
    pub rock: Option<Ground>,
}

/// Height of the crests at `p` over the plaza, without the cleft.
fn crest(p: Vec2, rough: f32) -> f32 {
    let at = Vec2::new(p.x, p.y.abs());
    // The northern ridge is a little higher and set farther back.
    let own = if p.y > 0.0 { 1.0 } else { 0.93 };
    let mut best = f32::MIN;
    for line in CRESTS {
        for w in line.windows(2) {
            let (a, b) = (Vec2::new(w[0].0, w[0].1), Vec2::new(w[1].0, w[1].1));
            let t = ((at - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            let top = (w[0].2 + (w[1].2 - w[0].2) * t) * own;
            best = best.max(top - at.distance(a.lerp(b, t)) * 1.22);
        }
    }
    best + rough
}

pub(crate) fn mountain(seed: u64, p: Vec2, cell_m: f32, base: f32) -> Option<Mountain> {
    let near = 1.0 - smoothstep(150.0, 900.0, cell_m);
    let d = shelf(p);
    if near <= 0.0 || d > 1_900.0 {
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
    let broad = noise(0x7A3E_0001, 620.0);
    let mid = noise(0x7A3E_0002, 190.0);
    let small = noise(0x7A3E_0003, 52.0);
    let fine = noise(0x7A3E_0004, 15.0);
    let crags = ridged_fbm2(seed ^ 0x7A3E_0005, world / 330.0, 4, 2.1, 0.5);

    // The cliff goes down in steps, with buttresses of rock.
    let out = (d - 3.0 + (mid * 46.0 + small * 13.0) * smoothstep(2.0, 60.0, d)).max(0.0);
    let out = (out + (crags - 0.5) * 95.0 * smoothstep(8.0, 70.0, out)).max(0.0);
    let run = (165.0 + 55.0 * broad).max(cell_m * 1.5);
    let valley = PLAZA_M - DROP_M + broad * 110.0 + mid * 40.0 + small * 9.0;
    let fall = smoothstep(0.0, run, out);
    let ledge = (fall * 5.0 + 0.5 * mid).floor() / 5.0;
    let stepped = fall + (ledge.clamp(0.0, 1.0) - fall) * 0.22 * smoothstep(0.05, 0.3, fall);
    let foot = PLAZA_M + (valley - PLAZA_M) * stepped.clamp(0.0, 1.0);
    let far = smoothstep(420.0, 1_850.0, d + 210.0 * broad + 60.0 * mid);
    let mut height = foot + (base - foot) * far;

    // The ridges begin where the tower ends, and grow out of its flanks.
    let aside = p.y.abs();
    let rough = (crags - 0.45) * 150.0 + mid * 42.0 + small * 20.0 + fine * 5.0;
    let start = -62.0 - 1.35 * (aside - 400.0).max(0.0);
    let grown = smoothstep(start, 18.0 - 0.6 * (aside - 400.0).max(0.0), p.x);
    let cleft = 34.0 + 0.21 * (p.x - 62.0).max(0.0) + mid * 10.0 * smoothstep(80.0, 200.0, p.x);
    let wall = smoothstep(cleft, cleft + 52.0 + 0.05 * p.x.max(0.0), aside);
    let floor = PLAZA_M - 0.5 - 0.30 * (p.x - 50.0).max(0.0);
    // Behind the tower the shelf falls away between the ridges.
    if p.x > 0.0 {
        let gorge = floor.max(valley) + small * 6.0 * smoothstep(60.0, 160.0, p.x);
        let within = 1.0 - smoothstep(cleft + 60.0, cleft + 240.0, aside);
        height += (gorge.min(height) - height) * within * (1.0 - far);
    }
    let top = crest(p, rough);
    let ridge = if grown > 0.0 && wall > 0.0 {
        height + (PLAZA_M + top - height).max(0.0) * grown * wall
    } else {
        f32::MIN
    };
    let on_ridge = ridge > height;
    height = height.max(ridge);
    // Level layers of harder and softer rock stand out of the cliffs.
    let steep = if on_ridge {
        grown.min(wall) * smoothstep(0.0, 90.0, height - PLAZA_M + DROP_M)
    } else {
        smoothstep(0.03, 0.15, stepped) * (1.0 - smoothstep(0.85, 0.99, stepped))
    } * (1.0 - far);
    let layer = |height: f32, size: f32| {
        let s = (height + broad * 60.0 + mid * 21.0 + small * 7.0) / size;
        let up = smoothstep(0.30, 0.78, s.fract()) - s.fract();
        up * size * steep * (1.0 - smoothstep(size * 0.35, size * 0.9, cell_m))
    };
    height += layer(height, 43.0) * (0.45 + 0.6 * mid).clamp(0.0, 0.8);
    height += layer(height, 13.0) * (0.35 - 0.7 * small).clamp(0.0, 0.6);
    let band = ((height + mid * 14.0) / 19.0).floor();
    let rock = match hash2(seed ^ 0x7A3E_0006, band as i64, 7) % 5 {
        0 | 1 => Ground::HighlandRock,
        2 => Ground::Cremstone,
        _ => Ground::Shale,
    };
    // Keep the ground as it is far out.
    let weight = near * (1.0 - smoothstep(1_500.0, 1_900.0, d));
    Some(Mountain {
        height: base + (height - base) * weight,
        weight: weight * (1.0 - far),
        shelf: d < -1.0 && !on_ridge && p.x < 40.0,
        rock: (steep > 0.45 && cell_m < 40.0).then_some(rock),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tower_stands_on_a_level_shelf_over_a_valley() {
        let at = |x: f32, y: f32| mountain(7, Vec2::new(x, y), 2.0, 4_050.0).unwrap();
        for (x, y) in [
            (-1_250.0, 0.0),
            (-900.0, 300.0),
            (-480.0, 0.0),
            (-40.0, 0.0),
        ] {
            assert_eq!(at(x, y).height, PLAZA_M, "at {x}, {y}");
            assert!(at(x, y).shelf);
        }
        assert!(at(-1_600.0, 0.0).height < PLAZA_M - 200.0);
        // Ridges on both sides of the window, and a way out between them.
        for side in [-1.0, 1.0] {
            assert!(at(60.0, side * 190.0).height > PLAZA_M + 400.0);
        }
        for x in [80.0, 200.0, 500.0] {
            assert!(at(x, 0.0).height < PLAZA_M);
        }
    }
}
