//! The sheetwing, a flyer of our own: flat as a sheet, with a long tail. It beats its wings in a wave from the body to
//! the tips and glides a good part of the time.

use std::f32::consts::TAU;

use glam::{DVec3, Quat, Vec3, vec3};

use crate::JOINTS;
use crate::solve::{Pose, Xf};

/// Joints in the places of those of a person. Of the others nothing hangs.
pub const BODY: usize = 1;
/// From the root to the tip, the left one first.
pub const WINGS: [[usize; 3]; 2] = [[2, 3, 4], [5, 6, 7]];
pub const TAIL: [usize; 5] = [8, 9, 10, 11, 12];

/// Where each part of a left wing begins, from the one before, and the parts of the tail, for one of size 1.
pub const WING: [Vec3; 3] = [
    vec3(0.05, 0.16, 0.02),
    vec3(-0.05, 0.50, 0.0),
    vec3(-0.12, 0.50, 0.0),
];
pub const TAIL_ROOT: Vec3 = vec3(-0.72, 0.0, 0.0);
pub const TAIL_PART: f32 = 0.38;
/// How far one of size 1 reaches from its middle.
pub const REACH: f32 = 2.8;

/// One in the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheetwing {
    pub pos: DVec3,
    pub yaw: f32,
    /// Nose up, and to the left.
    pub climb: f32,
    pub bank: f32,
    /// Phase of its wings in radians, and how far they go.
    pub beat: f32,
    pub effort: f32,
    pub size: f32,
    pub seed: u32,
}

fn mirror(p: Vec3, k: usize) -> Vec3 {
    if k == 0 { p } else { vec3(p.x, -p.y, p.z) }
}

fn chain(bend: impl Fn(usize) -> f32, sway: impl Fn(usize) -> Quat, size: f32) -> [Xf; JOINTS] {
    let mut joints = [Xf::default(); JOINTS];
    for (side, wing) in WINGS.iter().enumerate() {
        let mut at = joints[BODY];
        for (k, joint) in wing.iter().enumerate() {
            at.pos += at.rot * mirror(WING[k], side) * size;
            at.rot *= Quat::from_rotation_x(bend(k) * [1.0, -1.0][side]);
            joints[*joint] = at;
        }
    }
    let mut at = joints[BODY];
    for (k, joint) in TAIL.iter().enumerate() {
        let step = match k {
            0 => TAIL_ROOT,
            _ => Vec3::NEG_X * TAIL_PART,
        };
        at.pos += at.rot * step * size;
        at.rot *= sway(k);
        joints[*joint] = at;
    }
    joints
}

pub fn rest() -> [Xf; JOINTS] {
    chain(|_| 0.0, |_| Quat::IDENTITY, 1.0)
}

pub fn pose(b: &Sheetwing) -> Pose {
    // The tips follow the roots, and hang a little when it glides.
    let bend = |k: usize| {
        let wave = (b.beat - 0.95 * k as f32).sin();
        [0.12, -0.05, -0.09][k] + b.effort * [0.42, 0.40, 0.45][k] * wave
    };
    let slow = b.beat / TAU * 2.3 + b.seed as f32 % 97.0;
    let sway = |k: usize| {
        let late = k as f32 * 0.8;
        Quat::from_rotation_z(0.13 * (slow - late).sin() - 0.10 * b.bank)
            * Quat::from_rotation_y(0.10 * (slow * 0.7 - late).cos() - 0.02)
    };
    let mut joints = chain(bend, sway, b.size);
    // The body goes up while the wings go down.
    let nod = 0.07 * b.effort * (b.beat + 0.4).cos();
    let turn = Quat::from_rotation_z(b.yaw)
        * Quat::from_rotation_y(-b.climb + nod)
        * Quat::from_rotation_x(-b.bank);
    let lift = Vec3::Z * (-0.12 * b.effort * b.size * b.beat.sin());
    for j in &mut joints {
        j.pos = turn * j.pos + lift;
        j.rot = turn * j.rot;
    }
    Pose {
        origin: b.pos,
        joints,
    }
}
