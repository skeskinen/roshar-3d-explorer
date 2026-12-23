//! Flying the camera from one view to another: up, across and down in one smooth move.
//!
//! The path is the one of van Wijk and Nuij, "Smooth and efficient zooming and panning" (2003), with
//! the height above the ground as the size of the picture. It looks equally fast all the way.

use glam::DVec3;
use roshar_render::View;

/// How far to rise on the way: more is higher and shorter.
const RHO: f64 = 1.3;
/// Seconds for each unit of the path's length.
const PACE: f64 = 0.55;

#[derive(Clone, Debug)]
pub struct Flight {
    from: View,
    to: View,
    /// Height above the ground at both ends, and the height of the ground there.
    heights: (f64, f64),
    grounds: (f64, f64),
    distance: f64,
    /// Hyperbolic angle at the start and the length of the path.
    r0: f64,
    length: f64,
    seconds: f64,
    elapsed: f64,
}

impl Flight {
    /// `grounds` is the height of the ground under each view.
    pub fn new(from: &View, to: &View, grounds: (f64, f64)) -> Self {
        let distance = from.eye.truncate().distance(to.eye.truncate());
        let w0 = (from.eye.z - grounds.0).max(1.0);
        let w1 = (to.eye.z - grounds.1).max(1.0);
        // Too short to rise for: straight there.
        let far = distance > 0.01 * w0.min(w1);
        let (r0, length) = if far {
            let k = RHO.powi(4) * distance * distance;
            let r = |b: f64| (-b).asinh();
            let r0 = r((w1 * w1 - w0 * w0 + k) / (2.0 * w0 * RHO * RHO * distance));
            let r1 = r((w1 * w1 - w0 * w0 - k) / (2.0 * w1 * RHO * RHO * distance));
            (r0, (r1 - r0) / RHO)
        } else {
            (0.0, (w1 / w0).ln().abs() / RHO)
        };
        let turn = (turn(from.yaw, to.yaw).abs() + (to.pitch - from.pitch).abs()) as f64;
        Self {
            from: *from,
            to: *to,
            heights: (w0, w1),
            grounds,
            distance: if far { distance } else { 0.0 },
            r0,
            length,
            seconds: (length * PACE).max(turn * 0.5).clamp(0.3, 7.0),
            elapsed: 0.0,
        }
    }

    /// Move `view` along. Returns true once it has arrived.
    pub fn advance(&mut self, view: &mut View, dt: f64) -> bool {
        self.elapsed += dt;
        let t = (self.elapsed / self.seconds).min(1.0);
        let end = t >= 1.0;
        let t = t * t * (3.0 - 2.0 * t);
        let (from, to) = (&self.from, &self.to);
        if end {
            view.eye = to.eye;
        } else {
            let (w0, w1) = self.heights;
            let (across, height) = if self.distance > 0.0 {
                let at = RHO * self.length * t + self.r0;
                let u = w0 / (RHO * RHO) * (self.r0.cosh() * at.tanh() - self.r0.sinh());
                (u / self.distance, w0 * self.r0.cosh() / at.cosh())
            } else {
                (t, w0 * (w1 / w0).powf(t))
            };
            let ground = self.grounds.0 + (self.grounds.1 - self.grounds.0) * across;
            let xy = (from.eye.truncate()).lerp(to.eye.truncate(), across);
            view.eye = DVec3::new(xy.x, xy.y, ground + height);
        }
        view.yaw = from.yaw + turn(from.yaw, to.yaw) * t as f32;
        view.pitch = from.pitch + (to.pitch - from.pitch) * t as f32;
        view.fov = from.fov + (to.fov - from.fov) * t as f32;
        end
    }
}

/// The shorter way around from one direction to another.
fn turn(from: f32, to: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (to - from + PI).rem_euclid(TAU) - PI
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(x: f64, z: f64, yaw: f32) -> View {
        View {
            eye: DVec3::new(x, 0.0, z),
            yaw,
            pitch: -0.5,
            fov: 1.0,
            aspect: 1.5,
            time: 0.0,
        }
    }

    #[test]
    fn flights_rise_over_long_ways_and_arrive_exactly() {
        for (from, to, rises) in [
            (view(0.0, 400.0, 3.0), view(900_000.0, 300.0, -3.0), true),
            (view(0.0, 900_000.0, 0.0), view(1_000.0, 300.0, 1.0), false),
            (view(5.0, 300.0, 0.0), view(5.0, 90_000.0, 0.0), false),
            (view(5.0, 300.0, 0.0), view(5.0, 300.0, 0.0), false),
        ] {
            let mut flight = Flight::new(&from, &to, (0.0, 0.0));
            let mut at = from;
            let (mut top, mut x, mut steps) = (0.0_f64, from.eye.x, 0);
            while !flight.advance(&mut at, 1.0 / 60.0) {
                assert!(at.eye.is_finite() && at.eye.z > 200.0, "{at:?}");
                assert!(at.eye.x >= x - 1e-6, "never backwards");
                (top, x, steps) = (top.max(at.eye.z), at.eye.x, steps + 1);
            }
            assert!(steps <= 7 * 60);
            assert_eq!(at.eye, to.eye);
            assert_eq!(top > 200_000.0 && rises, rises);
            // The short way around.
            assert!((at.yaw - from.yaw).abs() < 1.1);
            assert!(turn(at.yaw, to.yaw).abs() < 1e-5);
        }
    }
}
