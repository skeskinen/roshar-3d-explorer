//! What a figure does with its arms and trunk while it stands or walks.
//!
//! An action only says where hands and gaze should be. `Follower` makes any change from one to another a quick movement.

use glam::{Quat, Vec3, vec3};

use crate::skeleton::Body;
use crate::solve::{Hold, Targets};
use crate::state::{State, smooth};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Act {
    #[default]
    Nothing,
    /// Speaks with its hands now and then, and listens in between.
    Talk,
    /// Handles wares on a counter before it.
    Browse,
    /// Carries something the width of its body before the belly.
    Basket,
    /// Carries something on the left shoulder.
    Sack,
    /// Holds a spear upright in the right hand, its butt on the ground.
    Post,
    /// Thrusts and parries with a spear, over and over. Figures whose `clock` is the same do it together.
    Drill,
    /// Fights with a spear against someone 2.2 m ahead who does the same, one of them the first and one not. Their
    /// `clock`s are the same, so that one parries what the other strikes.
    Duel(bool),
    /// Sits on something as high as `State::seat`: on the ground with its knees drawn up.
    Sit,
    /// Carries a beam on its shoulders with others, both hands on a bar before it.
    Haul,
    /// Jumps or falls, see `State::rise`.
    Leap,
}

/// Seconds for one round of the drill.
const ROUND: f64 = 3.8;

/// A moment of the drill: right wrist, left wrist, each from its shoulder, and how far the hips are forward.
type Key = (f32, Vec3, Vec3, f32);
const DRILL: [Key; 8] = [
    // Ready, the right hand at the hip.
    (0.00, vec3(-0.06, 0.02, -0.40), vec3(0.36, 0.0, -0.335), 0.0),
    (
        0.16,
        vec3(-0.12, 0.02, -0.37),
        vec3(0.32, 0.0, -0.33),
        -0.02,
    ),
    // Thrust.
    (
        0.25,
        vec3(0.20, 0.10, -0.29),
        vec3(0.46, -0.06, -0.25),
        0.10,
    ),
    (
        0.34,
        vec3(0.20, 0.10, -0.29),
        vec3(0.46, -0.06, -0.25),
        0.10,
    ),
    (0.50, vec3(-0.06, 0.02, -0.40), vec3(0.36, 0.0, -0.335), 0.0),
    // Raised across, to parry.
    (0.64, vec3(0.20, 0.06, -0.30), vec3(0.38, 0.0, 0.02), -0.02),
    (0.78, vec3(0.20, 0.06, -0.30), vec3(0.38, 0.0, 0.02), -0.02),
    (1.00, vec3(-0.06, 0.02, -0.40), vec3(0.36, 0.0, -0.335), 0.0),
];

const READY: [Vec3; 2] = [vec3(-0.06, 0.02, -0.40), vec3(0.36, 0.0, -0.335)];

/// Seconds for one blow, and the share of them after which shafts meet.
pub const BLOW: f64 = 1.75;
pub const MEET: f32 = 0.40;

/// One key moment after another: ready, back for it, the blow, held for a moment, and ready.
const fn strike(back: [Vec3; 2], hit: [Vec3; 2]) -> [Key; 5] {
    [
        (0.00, READY[0], READY[1], 0.0),
        (0.24, back[0], back[1], -0.03),
        (MEET, hit[0], hit[1], 0.11),
        (0.50, hit[0], hit[1], 0.11),
        (0.86, READY[0], READY[1], 0.0),
    ]
}

const fn parry(meet: [Vec3; 2]) -> [Key; 5] {
    [
        (0.00, READY[0], READY[1], 0.0),
        (0.16, READY[0], READY[1], 0.0),
        (MEET, meet[0], meet[1], -0.02),
        (0.52, meet[0], meet[1], -0.03),
        (0.90, READY[0], READY[1], 0.0),
    ]
}

/// To the face, to the legs, and from above.
const STRIKES: [[Key; 5]; 3] = [
    strike(
        [vec3(-0.14, 0.02, -0.34), vec3(0.30, 0.0, -0.24)],
        [vec3(0.20, 0.10, -0.27), vec3(0.46, -0.06, -0.14)],
    ),
    strike(
        [vec3(-0.12, 0.02, -0.28), vec3(0.32, 0.0, -0.36)],
        [vec3(0.18, 0.10, -0.24), vec3(0.42, -0.05, -0.38)],
    ),
    strike(
        [vec3(0.10, 0.05, -0.04), vec3(0.24, 0.0, 0.26)],
        [vec3(0.10, 0.08, -0.30), vec3(0.46, -0.04, -0.16)],
    ),
];
const PARRIES: [[Key; 5]; 3] = [
    parry([vec3(0.20, 0.12, -0.30), vec3(0.38, 0.14, 0.02)]),
    parry([vec3(0.16, 0.06, -0.22), vec3(0.36, 0.05, -0.45)]),
    parry([vec3(0.26, 0.04, -0.10), vec3(0.36, 0.0, 0.14)]),
];

/// How far a blow is, `0..1`, which it is, and whether the first or the other of two strikes it.
fn blow(clock: f64, first: bool) -> (f32, u32, bool) {
    let n = (clock / BLOW).floor();
    let kind = (n as i64 as u32).wrapping_mul(0x9E37_79B9) >> 16;
    let at = (clock / BLOW - n) as f32;
    (at, kind % 3, first == (n.rem_euclid(2.0) == 0.0))
}

/// Between the key moments: right wrist, left wrist, and the way of the hips.
fn along(keys: &[Key], at: f32) -> (Vec3, Vec3, f32) {
    let next = keys.iter().position(|k| k.0 > at).unwrap_or(keys.len() - 1);
    let (a, b) = (keys[next - 1], keys[next]);
    let u = smooth(a.0, b.0, at);
    (a.1.lerp(b.1, u), a.2.lerp(b.2, u), a.3 + (b.3 - a.3) * u)
}

impl Act {
    /// Which hands close around a shaft, left and right.
    pub fn grips(self) -> [bool; 2] {
        match self {
            Act::Post => [false, true],
            Act::Drill | Act::Duel(_) => [true, true],
            _ => [false, false],
        }
    }

    /// Which hands are closed.
    pub fn fists(self) -> [bool; 2] {
        match self {
            Act::Haul => [true, true],
            _ => self.grips(),
        }
    }

    /// How far the left foot stands before the right one.
    pub(crate) fn stagger(self) -> f32 {
        match self {
            Act::Drill | Act::Duel(_) => 0.42,
            _ => 0.0,
        }
    }
}

impl State {
    /// How far the head bows for what the figure does, radians.
    pub(crate) fn bow(&self) -> f32 {
        match self.act {
            Act::Browse => 0.42 + 0.14 * self.drift(31, 3.0),
            Act::Basket => 0.05,
            Act::Sit => 0.10 + 0.12 * self.drift(34, 5.0),
            Act::Talk => 0.07 * self.drift(32, 0.8) * self.speaks(),
            _ => 0.0,
        }
    }

    /// Whether it says something, `0..1`.
    fn speaks(&self) -> f32 {
        smooth(-0.15, 0.25, self.drift(33, 6.0))
    }

    /// Changes the targets of a figure that only stands or walks. `still` is 1 when it stands.
    pub(crate) fn act_on(&self, body: &Body, still: f32, t: &mut Targets) {
        let s = body.scale();
        let bob = 0.006 * (self.clock * 1.5).sin() as f32;
        let hold = |wrist: Vec3, elbow: Vec3, hand: Quat| Hold {
            wrist: (wrist + Vec3::Z * bob * still) * s,
            elbow: elbow.normalize(),
            hand,
        };
        // Turns the palm, which faces inwards, up by an angle.
        let palm = |side: f32, up: f32| Quat::from_rotation_z(side * up);
        t.grips = self.act.grips().map(|g| g as u8 as f32);
        match self.act {
            Act::Nothing => {}
            Act::Sit => {
                // From the ground to a bench.
                let up = (self.seat / (0.44 * s)).clamp(0.0, 1.1);
                let mix = |low: f32, high: f32| low + (high - low) * up;
                let down = smooth(0.0, 1.0, self.sat);
                // Over the feet for as long as it can.
                let back = smooth(0.25, 1.0, self.sat);
                let lean = 0.75 * (std::f32::consts::PI * self.sat).sin().max(0.0);
                t.pelvis += vec3(mix(-0.37, -0.35) * back, 0.0, mix(-0.80, -0.385) * down) * s;
                t.pelvis_rot *= Quat::from_rotation_y(0.6 * lean - mix(0.16, 0.06) * down);
                t.spine *= Quat::from_rotation_y(0.4 * lean + mix(0.24, 0.16) * down);
                t.chest *= Quat::from_rotation_y(mix(0.16, 0.10) * down);
                let level = Quat::from_rotation_y(-lean - mix(0.24, 0.20) * down);
                t.neck *= Quat::IDENTITY.slerp(level, 0.6);
                t.head *= Quat::IDENTITY.slerp(level, 0.4);
                t.hands = [0, 1].map(|k| {
                    let side = [1.0f32, -1.0][k];
                    // Forearms on the knees, or hands on the thighs.
                    let low = vec3(0.385, -0.050 * side, -0.165);
                    let to = low.lerp(vec3(0.325, -0.040 * side, -0.335), up.min(1.0));
                    let on = hold(to, vec3(-0.3, side * 0.7, -0.6), palm(side, -0.7));
                    let h = t.hands[k];
                    let ahead = vec3(0.30, side * 0.02, -0.40) * s;
                    // Reaching ahead on the way.
                    let way = h.wrist.lerp(ahead, smooth(0.0, 0.5, self.sat));
                    Hold {
                        wrist: way.lerp(on.wrist, back),
                        elbow: h.elbow.lerp(on.elbow, back).normalize_or(on.elbow),
                        hand: h.hand.slerp(on.hand, back),
                    }
                });
            }
            Act::Haul => {
                t.hands = [1.0f32, -1.0].map(|side| {
                    let to = vec3(0.205, side * 0.055, 0.035);
                    hold(to, vec3(0.1, side * 0.35, -0.9), palm(side, 1.45))
                });
                t.clavicles = [1.0f32, -1.0].map(|side| Quat::from_rotation_x(side * 0.07));
                t.chest = Quat::IDENTITY.slerp(t.chest, 0.4);
                t.neck *= Quat::from_rotation_y(0.10);
            }
            Act::Talk => {
                let speaks = self.speaks() * still;
                for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
                    let d = |n: u32, seconds: f64| self.drift(40 + n + 10 * k as u32, seconds);
                    // Mostly one hand, sometimes both.
                    let lifts = speaks * smooth(-0.35, 0.25, d(0, 4.0) - side * 0.15);
                    let to = vec3(
                        0.24 + 0.07 * d(1, 0.9),
                        side * (0.02 + 0.07 * d(2, 1.1)),
                        -0.27 + 0.09 * d(3, 0.8),
                    );
                    let up = hold(
                        to,
                        vec3(-0.5, side * 0.35, -0.8),
                        palm(side, 0.9 + 0.5 * d(4, 1.3)),
                    );
                    let h = &mut t.hands[k];
                    h.wrist = h.wrist.lerp(up.wrist, lifts);
                    h.elbow = h.elbow.lerp(up.elbow, lifts).normalize_or(up.elbow);
                    h.hand = h.hand.slerp(up.hand, lifts);
                }
            }
            Act::Browse => {
                // Each hand goes to the counter for a while.
                for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
                    let d = |n: u32, seconds: f64| self.drift(60 + n + 10 * k as u32, seconds);
                    let lifts = still * smooth(-0.30, 0.10, d(0, 5.0) - side * 0.2);
                    let to = vec3(
                        0.36 + 0.06 * d(1, 1.6),
                        side * (-0.02 + 0.09 * d(2, 2.1)),
                        -0.33 + 0.03 * d(3, 1.4),
                    );
                    let on = hold(to, vec3(-0.6, side * 0.4, -0.7), palm(side, -1.1));
                    let h = &mut t.hands[k];
                    h.wrist = h.wrist.lerp(on.wrist, lifts);
                    h.elbow = h.elbow.lerp(on.elbow, lifts).normalize_or(on.elbow);
                    h.hand = h.hand.slerp(on.hand, lifts);
                }
            }
            Act::Basket => {
                t.hands = [1.0f32, -1.0].map(|side| {
                    let to = vec3(0.265, -side * 0.020, -0.345);
                    hold(to, vec3(-0.8, side * 0.5, -0.4), palm(side, 0.15))
                });
                // The arms are not free to swing, and the weight pulls forward.
                t.chest = Quat::IDENTITY.slerp(t.chest, 0.5) * Quat::from_rotation_y(-0.05);
            }
            Act::Sack => {
                let to = vec3(0.165, -0.035, 0.150);
                t.hands[0] = hold(to, vec3(0.05, 0.40, -0.9), Quat::from_rotation_y(-0.5));
                t.clavicles[0] = Quat::from_rotation_x(0.10);
                t.spine *= Quat::from_rotation_x(0.06);
                t.neck *= Quat::from_rotation_x(0.08);
            }
            Act::Leap => {
                // Arms out for balance, legs bent and one before the other.
                let up = smooth(0.0, 1.0, self.air);
                for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
                    let sway = 0.03 * (self.clock * 5.0 + k as f64).sin() as f32;
                    let to = vec3(0.10 - 0.06 * side, side * (0.24 + sway), -0.30 + sway);
                    let out = hold(to, vec3(-0.6, side * 0.5, -0.5), palm(side, 0.4));
                    let h = &mut t.hands[k];
                    h.wrist = h.wrist.lerp(out.wrist, up);
                    h.elbow = h.elbow.lerp(out.elbow, up).normalize_or(out.elbow);
                    h.hand = h.hand.slerp(out.hand, up);
                }
                t.spine *= Quat::from_rotation_y(0.10 * up);
            }
            Act::Post => {
                // The butt leaves the ground to walk.
                let lift = 0.09 * (1.0 - still);
                let to = vec3(0.235, -0.055, -0.085 + lift);
                t.hands[1] = hold(to, vec3(-0.2, -0.5, -0.9), Quat::from_rotation_z(0.35));
                // Upright however the chest moves.
                t.held = Quat::from_rotation_y(0.03);
            }
            Act::Drill | Act::Duel(_) => {
                let (right, left, on) = match self.act {
                    Act::Duel(first) => {
                        let (at, kind, strikes) = blow(self.clock, first);
                        let k = kind as usize;
                        along(if strikes { &STRIKES[k] } else { &PARRIES[k] }, at)
                    }
                    _ => along(&DRILL, (self.clock / ROUND).rem_euclid(1.0) as f32),
                };
                t.hands = [
                    hold(left, vec3(-0.1, 0.5, -0.9), palm(1.0, 0.5)),
                    hold(right, vec3(-0.9, -0.5, -0.1), palm(-1.0, -0.3)),
                ];
                t.pelvis += vec3(on, 0.0, -0.055 - 0.25 * on.max(0.0)) * s;
                // The left side goes first.
                let side = Quat::from_rotation_z(-0.30 + 1.6 * on);
                t.pelvis_rot *= Quat::from_rotation_z(-0.25);
                t.chest *= side;
                t.neck *= side.inverse() * Quat::from_rotation_z(0.25);
                t.held = Quat::from_rotation_y(1.2);
                t.slide = 0.72;
            }
        }
    }
}
