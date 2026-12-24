//! Figures off the ground for longer than a leap: falling, flying, and coming down hard.
//!
//! Their limbs are posed as if they stood; then the whole body is tilted around its hips.

use std::f32::consts::FRAC_PI_2;

use glam::{Quat, Vec2, Vec3, vec3};

use crate::act::Act;
use crate::skeleton::Body;
use crate::solve::{Hold, Pose, Targets};
use crate::state::{State, smooth};

/// Metres per second, and per second squared.
pub(crate) const FASTEST: f32 = 60.0;
pub(crate) const PUSH: f32 = 17.0;
/// Seconds from a hard landing until it stands again.
const RISES: f32 = 1.5;

impl Act {
    /// Whether nothing carries it.
    pub fn aloft(self) -> bool {
        matches!(self, Act::Leap | Act::Fly)
    }
}

impl State {
    /// How far a leap has become a fall: spread out and face down, until the ground is near. `0..1`
    fn falls(&self) -> f32 {
        if self.act != Act::Leap {
            return 0.0;
        }
        let down = -self.rise;
        smooth(6.5, 13.0, down) * smooth(0.25, 0.75, self.below / down.max(1.0))
    }

    /// How far it flies ahead rather than hangs in the air, `0..1`.
    fn rushes(&self) -> f32 {
        smooth(1.0, 13.0, self.velocity.length()) * smooth(0.0, 1.0, self.soar)
    }

    /// The angle of its way over the horizon.
    fn climbs(&self) -> f32 {
        self.rise.atan2(self.velocity.length().max(0.1))
    }

    /// How deep it is in its knees after it came down hard, `0..1`.
    fn crouches(&self) -> f32 {
        smooth(0.0, 0.62, self.sunk)
    }

    /// Lean the body into its way through the air.
    pub(crate) fn tilt(&mut self, dt: f32) {
        self.sunk = (self.sunk - dt / RISES).max(0.0);
        let flies = self.act == Act::Fly;
        self.soar = (self.soar + if flies { dt } else { -dt } / 0.3).clamp(0.0, 1.0);
        let rush = self.rushes();
        // Head first, along its way.
        let lean = 0.92 * rush * (FRAC_PI_2 - self.climbs()) + 1.25 * self.falls();
        let pull = Vec2::from_angle(-self.yaw).rotate(self.pull) / 9.81;
        let roll = -0.8 * pull.y.atan() * rush;
        let time = if self.act.aloft() { 0.24 } else { 0.08 };
        let ease = 1.0 - (-dt / time).exp();
        self.lean += (lean - self.lean) * ease;
        self.roll += (roll - self.roll) * ease;
    }

    /// Where an ankle hangs, ahead of the body, beside it and over the ground it would stand on, in measures of the
    /// reference body; and the pitch of the foot. `first` is the leg that was ahead.
    pub(crate) fn dangles(&self, side: f32, first: bool) -> (Vec3, f32) {
        let k = (side < 0.0) as u32;
        let leap = if first {
            vec3(0.20, side * 0.10, 0.36)
        } else {
            vec3(-0.22, side * 0.10, 0.28)
        };
        let sway = |n: u32, seconds: f64| self.drift(80 + n + 10 * k, seconds);
        // One knee a little drawn up; both behind when it is fast.
        let (x, z) = if first { (0.10, 0.27) } else { (-0.05, 0.12) };
        let hang = vec3(
            x + 0.03 * sway(0, 2.6),
            side * 0.10,
            z + 0.02 * sway(1, 3.1),
        );
        let trail = if first { 0.12 } else { 0.05 };
        let trail = vec3(-0.5 * trail - 0.02, side * 0.075, trail + 0.03);
        let (rush, soar) = (self.rushes(), smooth(0.0, 1.0, self.soar));
        let to = leap.lerp(hang.lerp(trail, rush), soar);
        let pitch = -0.45 - (0.30 + 0.45 * rush) * soar;
        let wide = vec3(
            -0.22 + 0.05 * sway(2, 0.5),
            side * (0.27 + 0.03 * sway(3, 0.7)),
            0.26 + 0.06 * sway(4, 0.45),
        );
        let falls = self.falls();
        (to.lerp(wide, falls), pitch - 0.45 * falls)
    }

    /// Changes the targets of a figure in the air. `hold` is a hand from its wrist, elbow and turned palm.
    pub(crate) fn float_on(
        &self,
        body: &Body,
        hold: impl Fn(Vec3, Vec3, f32) -> Hold,
        t: &mut Targets,
    ) {
        let up = smooth(0.0, 1.0, self.air);
        let (falls, rush) = (self.falls(), self.rushes());
        // The trunk of one who flies does not run on.
        let soar = smooth(0.0, 1.0, self.soar);
        let calm = up * soar;
        for q in [&mut t.pelvis_rot, &mut t.spine, &mut t.chest] {
            *q = q.slerp(Quat::IDENTITY, calm);
        }
        let hover = (self.clock * 1.6).sin() as f32 * 0.035 * (1.0 - rush);
        let still = Vec3::Z * (0.93 + hover) * body.scale();
        t.pelvis = t.pelvis.lerp(still, calm);
        for q in [&mut t.neck, &mut t.head] {
            *q = q.slerp(Quat::IDENTITY, up * rush);
        }
        for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
            let sway = 0.03 * (self.clock * 5.0 + k as f64).sin() as f32;
            let slow = 0.02 * self.drift(70 + k as u32, 2.4);
            let hang = vec3(0.06 + slow, side * (0.16 + slow), -0.51);
            let trail = vec3(-0.12, side * (0.09 + 0.3 * slow), -0.525);
            let out = vec3(0.10 - 0.06 * side, side * (0.24 + sway), -0.30 + sway);
            let reach = vec3(0.16 + sway, side * (0.40 - sway), 0.17 + 2.0 * sway);
            let to = out.lerp(reach, falls).lerp(hang.lerp(trail, rush), soar);
            let elbow = vec3(-0.6, side * 0.5, -0.5)
                .lerp(vec3(-0.3, side, -0.6), falls)
                .lerp(vec3(-0.9, side * 0.35, 0.0), soar);
            let palm = 0.4 + 0.5 * falls - 0.3 * rush;
            let out = hold(to, elbow, palm);
            let h = &mut t.hands[k];
            h.wrist = h.wrist.lerp(out.wrist, up);
            h.elbow = h.elbow.lerp(out.elbow, up).normalize_or(out.elbow);
            h.hand = h.hand.slerp(out.hand, up);
        }
        let bend = (0.10 - 0.40 * falls) * (1.0 - soar) - 0.10 * rush;
        t.spine *= Quat::from_rotation_y(bend * up);
        // Looking where it goes, as far as a neck bends.
        let ahead = (self.lean + self.climbs() * rush).clamp(0.0, 1.15) * (1.0 - 0.6 * falls);
        t.neck *= Quat::from_rotation_y(-0.5 * ahead);
        t.head *= Quat::from_rotation_y(-0.5 * ahead);
    }

    /// Changes the targets of a figure that came down hard: deep in its knees, a hand on the ground.
    pub(crate) fn crouch_on(
        &self,
        body: &Body,
        hold: impl Fn(Vec3, Vec3, f32) -> Hold,
        t: &mut Targets,
    ) {
        let deep = self.crouches();
        t.pelvis += vec3(-0.10, 0.0, -0.46) * body.scale() * deep;
        t.pelvis_rot *= Quat::from_rotation_y(0.42 * deep);
        t.spine *= Quat::from_rotation_y(0.36 * deep);
        t.chest *= Quat::from_rotation_y(0.22 * deep);
        t.neck *= Quat::from_rotation_y(-0.32 * deep);
        t.head *= Quat::from_rotation_y(-0.28 * deep);
        let hands = [
            hold(vec3(0.44, 0.04, -0.20), vec3(-0.3, 0.6, -0.4), 0.9),
            hold(vec3(-0.20, -0.28, -0.32), vec3(-0.7, -0.5, 0.2), 0.3),
        ];
        for (h, to) in t.hands.iter_mut().zip(hands) {
            h.wrist = h.wrist.lerp(to.wrist, deep);
            h.elbow = h.elbow.lerp(to.elbow, deep).normalize_or(to.elbow);
            h.hand = h.hand.slerp(to.hand, deep);
        }
    }

    /// Tilt a pose around its hips.
    pub(crate) fn tilted(&self, mut pose: Pose) -> Pose {
        if self.lean.abs() < 1e-3 && self.roll.abs() < 1e-3 {
            return pose;
        }
        let facing = Quat::from_rotation_z(self.yaw);
        let tilt = Quat::from_rotation_x(self.roll) * Quat::from_rotation_y(self.lean);
        let turn = facing * tilt * facing.inverse();
        let around = pose.joint(crate::Joint::Pelvis).pos;
        for x in &mut pose.joints[1..] {
            x.pos = around + turn * (x.pos - around);
            x.rot = (turn * x.rot).normalize();
        }
        pose
    }
}
