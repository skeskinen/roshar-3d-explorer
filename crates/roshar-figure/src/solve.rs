//! From targets to a pose: the trunk joint by joint, and limbs as two bones that reach.

use glam::{DVec3, Mat3, Quat, Vec2, Vec3};

use crate::skeleton::{Body, JOINTS, Joint, SHIN, THIGH};
use crate::state::{Foot, State};

/// A joint: where it is and how it is turned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Xf {
    pub pos: Vec3,
    pub rot: Quat,
}

/// All joints of a figure, in metres from `origin` along the axes of the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub origin: DVec3,
    pub joints: [Xf; JOINTS],
}

impl Pose {
    pub fn joint(&self, j: Joint) -> Xf {
        self.joints[j as usize]
    }

    /// Where a joint is in the world.
    pub fn at(&self, j: Joint) -> DVec3 {
        self.origin + self.joint(j).pos.as_dvec3()
    }
}

/// A hand's target, seen from its shoulder and turned like the chest.
#[derive(Clone, Copy, Debug)]
pub struct Hold {
    pub wrist: Vec3,
    /// Direction the elbow goes to.
    pub elbow: Vec3,
    /// The hand on the forearm.
    pub hand: Quat,
}

/// Where the parts of a body should be. The pelvis is given over the ground and turned like the figure, the rest of the
/// trunk each on the part before.
#[derive(Clone, Copy, Debug)]
pub struct Targets {
    pub(crate) ground: f64,
    pub pelvis: Vec3,
    pub pelvis_rot: Quat,
    pub spine: Quat,
    pub chest: Quat,
    pub neck: Quat,
    pub head: Quat,
    pub clavicles: [Quat; 2],
    pub hands: [Hold; 2],
    /// How what the right hand holds is turned on the figure, and how far it is moved along itself, in measures of the
    /// reference body.
    pub held: Quat,
    pub slide: f32,
    /// How firmly each hand is closed around it, `0..1`. If the left one is, it goes from hand to hand.
    pub grips: [f32; 2],
    pub(crate) feet: [Foot; 2],
}

/// The middle of a shaft in a closed hand: out from the palm, and down from the wrist.
const GRIP: Vec2 = Vec2::new(0.0315, 0.080);

/// The largest share of its length that a leg stretches to.
const STRETCH: f32 = 0.995;

/// About the larger of two, without a kink where they are equal.
pub(crate) fn soft_max(a: f32, b: f32, k: f32) -> f32 {
    0.5 * (a + b + ((a - b).powi(2) + k * k).sqrt())
}

/// Two bones of lengths `a` and `b` from the origin to `to`. Both hang along `-z` when straight and turn on their `y`
/// axis, which is to be about `hinge`; `fold` gives the way: 1 for a knee, -1 for an elbow.
pub(crate) fn reach(to: Vec3, a: f32, b: f32, hinge: Vec3, fold: f32) -> [Quat; 2] {
    // Folded to 150 degrees at most.
    let least = (a * a + b * b - 1.732 * a * b).sqrt();
    let d = to.length().clamp(least, (a + b) * 0.9995);
    let line = to.normalize_or(Vec3::NEG_Z);
    let hinge = hinge - line * hinge.dot(line);
    let hinge = hinge.normalize_or(line.any_orthonormal_vector());
    let along = (a * a - b * b + d * d) / (2.0 * d);
    let off = (a * a - along * along).max(0.0).sqrt();
    let joint = line * along + line.cross(hinge) * (fold * off);
    let bone = |v: Vec3| {
        let z = -v.normalize();
        Quat::from_mat3(&Mat3::from_cols(hinge.cross(z), hinge, z)).normalize()
    };
    [bone(joint), bone(line * d - joint)]
}

/// How high the hips are carried. It follows the feet a little late, so that no step goes through the whole body.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Level {
    pub at: f64,
    pub speed: f32,
}

impl Level {
    const PULL: f32 = 17.0;

    fn go(&mut self, to: f64, dt: f32) {
        let w = Self::PULL;
        let x = (self.at - to) as f32;
        let c = self.speed + w * x;
        let fall = (-w * dt).exp();
        self.at = to + ((x + c * dt) * fall) as f64;
        self.speed = (self.speed - c * w * dt) * fall;
    }
}

/// A foot that the leg cannot reach goes up on its ball, as far as it takes.
fn on_toes(f: &Foot, hip: DVec3, far: f32, body: &Body) -> Foot {
    let s = body.scale();
    let lack = |by: f32| hip.distance(f.rolled(by, s).ankle) as f32 - far;
    if lack(0.0) <= 0.0 {
        return *f;
    }
    // The least that is enough, or what helps most.
    const STEP: f32 = 0.05;
    let (mut by, mut least) = (0.0, lack(0.0));
    for k in 1..=16 {
        let x = lack(k as f32 * STEP);
        if x >= least {
            break;
        }
        by = if x > 0.0 {
            k as f32
        } else {
            k as f32 - 1.0 + least / (least - x)
        } * STEP;
        least = x;
        if x <= 0.0 {
            break;
        }
    }
    // Not while it still comes down on its heel.
    let flat = (1.0 - f.pitch / 0.12).clamp(0.0, 1.0);
    f.rolled(by * f.weight * flat, s)
}

pub(crate) fn solve(
    state: &State,
    body: &Body,
    t: &Targets,
    level: Option<(&mut Option<Level>, f32)>,
) -> Pose {
    use Joint::*;
    let s = body.scale();
    let origin = state.pos.extend(t.ground);
    let facing = Quat::from_rotation_z(state.yaw);
    let mut joints = [Xf::default(); JOINTS];
    let mut set = |j: Joint, pos: Vec3, rot: Quat| {
        joints[j as usize] = Xf { pos, rot };
        Xf { pos, rot }
    };
    set(Root, Vec3::ZERO, facing);

    let mut hips = facing * t.pelvis;
    let hips_rot = facing * t.pelvis_rot;
    let (thigh, shin) = (THIGH * s, SHIN * s);
    // Down until both feet can carry.
    let far = STRETCH * (thigh + shin);
    let drop = |hips: Vec3, feet: &[Foot; 2]| {
        let [l, r] = [(ThighL, &feet[0]), (ThighR, &feet[1])].map(|(j, f)| {
            let d = hips + hips_rot * body.offset(j) - (f.ankle - origin).as_vec3();
            let high = (far * far - d.truncate().length_squared()).max(0.0).sqrt();
            (d.z - high) * f.weight - 0.05 * (1.0 - f.weight)
        });
        soft_max(soft_max(l, r, 0.004), 0.0, 0.006)
    };
    let want = drop(hips, &t.feet);
    // What the next landings will ask for.
    let ahead = t.feet.map(|f| Foot {
        ankle: f.lands,
        weight: f.soon,
        ..f
    });
    let want = soft_max(want, drop(hips, &ahead), 0.004);
    let mut feet = t.feet;
    if let Some((level, dt)) = level {
        let to = t.ground - want as f64;
        let level = level.get_or_insert(Level { at: to, speed: 0.0 });
        // On a slope the whole way goes up or down.
        level.at += (state.goes().z * dt) as f64;
        level.go(to, dt);
        hips.z += (level.at - t.ground) as f32;
        for (f, j) in feet.iter_mut().zip([ThighL, ThighR]) {
            let hip = origin + (hips + hips_rot * body.offset(j)).as_dvec3();
            *f = on_toes(f, hip, far, body);
        }
        hips.z -= drop(hips, &feet);
    } else {
        hips.z -= want;
        hips.z -= drop(hips, &feet);
    }
    let ankles = feet.map(|f| (f.ankle - origin).as_vec3());

    let pelvis = set(Pelvis, hips, hips_rot);
    let on = |p: Xf, j: Joint, rot: Quat| (p.pos + p.rot * body.offset(j), p.rot * rot);
    let chain = |joints: &mut [Xf; JOINTS], p: Xf, j: Joint, rot: Quat| {
        let (pos, rot) = on(p, j, rot);
        joints[j as usize] = Xf { pos, rot };
        Xf { pos, rot }
    };
    let spine = chain(&mut joints, pelvis, Spine, t.spine);
    let chest = chain(&mut joints, spine, Chest, t.chest);
    let neck = chain(&mut joints, chest, Neck, t.neck);
    chain(&mut joints, neck, Head, t.head);

    for (k, [clavicle, upper, fore, hand]) in [
        [ClavicleL, UpperArmL, ForearmL, HandL],
        [ClavicleR, UpperArmR, ForearmR, HandR],
    ]
    .into_iter()
    .enumerate()
    {
        let h = &t.hands[k];
        let c = chain(&mut joints, chest, clavicle, t.clavicles[k]);
        let shoulder = on(c, upper, Quat::IDENTITY).0;
        let (a, b) = (-body.offset(fore).z, -body.offset(hand).z);
        // Slows down near full reach, so that the elbow does not snap.
        let want = h.wrist.length();
        let (full, soft) = ((a + b) * 0.999, (a + b) * 0.985);
        let got = if want > soft {
            soft + (full - soft) * (1.0 - (-(want - soft) / (full - soft)).exp())
        } else {
            want
        };
        let to = chest.rot * h.wrist * (got / want.max(1e-4));
        // A straight arm says little about where its elbow goes: then as elbows do, forward.
        let hinge = to.normalize_or(Vec3::NEG_Z).cross(chest.rot * h.elbow);
        let [ru, rf] = reach(to, a, b, hinge + chest.rot * Vec3::Y * 0.2, -1.0);
        let elbow = shoulder + ru * body.offset(fore);
        let wrist = elbow + rf * body.offset(hand);
        joints[upper as usize] = Xf {
            pos: shoulder,
            rot: ru,
        };
        joints[fore as usize] = Xf {
            pos: elbow,
            rot: rf,
        };
        joints[hand as usize] = Xf {
            pos: wrist,
            rot: rf * h.hand,
        };
    }
    // What is held lies across the palms, and the hands turn to let it.
    let mut held = facing * t.held;
    let middle = |x: Xf, side: f32| x.pos + x.rot * Vec3::new(0.0, side * -GRIP.x, -GRIP.y) * s;
    for _ in 0..2 {
        let along = held * Vec3::Z;
        let [l, r] = [HandL, HandR].map(|j| joints[j as usize]);
        let way = (middle(l, 1.0) - middle(r, -1.0)).normalize_or(along);
        let to = along.lerp(way, t.grips[0].clamp(0.0, 1.0));
        held = Quat::from_rotation_arc(along, to.normalize_or(along)) * held;
        for (j, grip) in [(HandL, t.grips[0]), (HandR, t.grips[1])] {
            let x = &mut joints[j as usize].rot;
            let turn = Quat::from_rotation_arc(*x * Vec3::X, held * Vec3::Z).to_scaled_axis();
            // As far as a wrist goes.
            let turn = turn.clamp_length_max(0.85) * grip.clamp(0.0, 1.0);
            *x = (Quat::from_scaled_axis(turn) * *x).normalize();
        }
    }
    let grip = middle(joints[HandR as usize], -1.0);
    joints[Held as usize] = Xf {
        pos: grip + held * Vec3::Z * (t.slide * s),
        rot: held,
    };

    for (k, [up, low, foot, toes]) in [[ThighL, ShinL, FootL, ToesL], [ThighR, ShinR, FootR, ToesR]]
        .into_iter()
        .enumerate()
    {
        let f = &feet[k];
        let hip = pelvis.pos + pelvis.rot * body.offset(up);
        // Knees go where pelvis and foot point.
        let across = pelvis.rot * Vec3::Y + f.on * Vec3::Y * 0.8 + facing * Vec3::Y * 0.5;
        let [rt, rs] = reach(ankles[k] - hip, thigh, shin, across, 1.0);
        let knee = hip + rt * body.offset(low);
        let ankle = knee + rs * body.offset(foot);
        joints[up as usize] = Xf { pos: hip, rot: rt };
        joints[low as usize] = Xf { pos: knee, rot: rs };
        joints[foot as usize] = Xf {
            pos: ankle,
            rot: f.rot(),
        };
        joints[toes as usize] = Xf {
            pos: ankle + f.rot() * body.offset(toes),
            rot: f.rot() * Quat::from_rotation_y(-f.toes),
        };
    }
    Pose { origin, joints }
}
