//! Feet of animals with many legs: each stands still while it carries, and lands where the body will be over it.

use std::f32::consts::PI;

use glam::{DVec2, DVec3};

use crate::state::smooth;

/// How an animal goes, for its feet.
pub(crate) trait Gait {
    /// Count of strides and phase of a leg; it stands during the first `duty` of the phase.
    fn step(&self, k: usize) -> (i64, f32);
    /// Where a foot stands when it is `strides` of a stride past the middle of its stand.
    fn stand(&self, k: usize, strides: f32) -> DVec2;
    /// Strides in a second.
    fn rate(&self) -> f32;
    fn speed(&self) -> f32;
    fn duty(&self) -> f32;
    /// How far a foot may be from the middle of its stand before it must step, and how high it is lifted.
    fn most_behind(&self) -> f32;
    fn lift(&self) -> f32;
    /// Strides in a second that a foot in the air is moved with at least.
    fn hurry(&self) -> f32;
    /// Whether it puts its feet where they stand best, two at a time, though it does not walk.
    fn settles(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Sole {
    pub on: DVec3,
    to: DVec3,
    /// Share of its way through the air.
    pub air: Option<f32>,
    count: i64,
}

/// Where the feet are after `dt` more seconds.
pub(crate) fn tread<const N: usize>(
    soles: &mut Option<[Sole; N]>,
    gait: &impl Gait,
    ground: &impl Fn(DVec2) -> f32,
    dt: f32,
) -> [DVec3; N] {
    let put = |xy: DVec2| xy.extend(ground(xy) as f64);
    let duty = gait.duty();
    let soles = soles.get_or_insert_with(|| {
        std::array::from_fn(|k| {
            let (count, phase) = gait.step(k);
            Sole {
                on: put(gait.stand(k, duty * 0.5 - phase.min(duty))),
                to: put(gait.stand(k, 1.0 + duty * 0.5 - phase)),
                air: (phase >= duty).then(|| (phase - duty) / (1.0 - duty)),
                // One that stands may still go up in this stride.
                count: if phase >= duty { count } else { count - 1 },
            }
        })
    });
    let mut in_air = soles.iter().filter(|s| s.air.is_some()).count();
    std::array::from_fn(|k| {
        let (count, phase) = gait.step(k);
        let sole = &mut soles[k];
        let behind = (gait.stand(k, 0.0) - sole.on.truncate()).as_vec2();
        let late = behind.length() > gait.most_behind();
        let due = phase >= duty && count > sole.count;
        let settles = gait.settles() && in_air < 2 && behind.length() > 0.12 * gait.most_behind();
        if sole.air.is_none() && ((due || late) && gait.speed() > 0.0 || settles) {
            in_air += 1;
            (sole.air, sole.count) = (Some(0.0), count);
            sole.to = sole.on;
        }
        let Some(u) = &mut sole.air else {
            return sole.on;
        };
        // It comes down in time, also when the animal stops.
        *u += dt * gait.rate().max(gait.hurry()) / (1.0 - duty);
        if *u >= 1.0 {
            (sole.on, sole.air) = (sole.to, None);
            return sole.on;
        }
        let u = *u;
        if u < 0.85 {
            // To where it will be in the middle of its stand.
            let lands = phase + (1.0 - u) * (1.0 - duty);
            let lifts = (lands - duty).floor() + 1.0 + duty;
            let left = 0.5 * (lands + lifts) - phase;
            sole.to = put(gait.stand(k, left * smooth(0.0, 0.35, gait.speed())));
        }
        let t = smooth(0.0, 1.0, u);
        let up = (PI * u).sin().powi(2) * gait.lift();
        sole.on.lerp(sole.to, t as f64) + DVec3::Z * up as f64
    })
}
