//! The tarnback, a grazer of our own: a shell like a shallow bowl, carried high on eight thin legs whose knees stand
//! over it. Rain fills the bowl. In a highstorm it lets itself down between its feet and waits.

use std::f32::consts::{FRAC_PI_2, TAU};

use glam::{DVec2, DVec3, Quat, Vec2, Vec3, vec3};

use crate::JOINTS;
use crate::solve::{Pose, Xf, reach};
use crate::state::{smooth, turned};
use crate::tread::{Gait, Sole, tread};

/// Joints of a tarnback, in the places of those of a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Part {
    Root,
    Shell,
    Neck,
    Head,
    Tail,
    /// Upper and lower half of the eight legs: left and right, from the front to the back.
    Leg,
    /// Long feelers that comb the ground for food.
    CombL = 21,
    CombR,
}

pub const LEGS: usize = 8;

/// Upper and lower half of leg `k`: even ones are on the left.
pub const fn leg(k: usize) -> [usize; 2] {
    [Part::Leg as usize + 2 * k, Part::Leg as usize + 2 * k + 1]
}

pub const UPPER: f32 = 3.3;
pub const LOWER: f32 = 6.2;
/// Height of the shell when it walks, and when it has let itself down.
pub const HIGH: f32 = 4.6;
const DOWN: f32 = 1.9;
/// From the shell to the joints of the neck, the head and the tail.
pub const NECK: Vec3 = vec3(2.35, 0.0, -0.55);
pub const HEAD: Vec3 = vec3(1.25, 0.0, -0.45);
pub const TAIL: Vec3 = vec3(-2.9, 0.0, -0.35);
/// From the head.
pub const COMB: Vec3 = vec3(0.42, 0.20, -0.12);
/// How far a foot stands out from the hip.
const OUT: f32 = 3.85;
const DUTY: f32 = 0.76;
/// Way of a full stride, metres.
const STRIDE: f32 = 4.4;
/// Height of the end of a leg over the ground.
pub const SOLE: f32 = 0.10;
/// How far one of size 1 reaches from its middle, with its legs.
pub const REACH: f32 = 8.0;

/// The way a leg points, looked at from above.
pub fn side(k: usize) -> Vec2 {
    let turn = [0.62f32, 1.25, 1.89, 2.52][k / 2];
    Vec2::from_angle(turn * [1.0, -1.0][k % 2])
}

/// Where a leg begins, from the middle of the shell.
pub fn hip(k: usize) -> Vec3 {
    let d = side(k);
    vec3(d.x * 2.0, d.y * 1.6, -0.42)
}

/// Straight and level, with its legs as it stands.
pub fn rest() -> [Xf; JOINTS] {
    let mut joints = [Xf::default(); JOINTS];
    let shell = Vec3::Z * HIGH;
    let mut set = |p: Part, pos: Vec3| joints[p as usize].pos = pos;
    set(Part::Shell, shell);
    set(Part::Neck, shell + NECK);
    set(Part::Head, shell + NECK + HEAD);
    set(Part::Tail, shell + TAIL);
    set(Part::CombL, shell + NECK + HEAD + COMB);
    set(
        Part::CombR,
        shell + NECK + HEAD + COMB * vec3(1.0, -1.0, 1.0),
    );
    for k in 0..LEGS {
        let [a, b] = leg(k);
        let d = side(k);
        let from = shell + hip(k);
        let foot = (hip(k).truncate() + d * OUT).extend(SOLE);
        let [upper, lower] = reach(foot - from, UPPER, LOWER, hinge(d), -1.0);
        joints[a] = Xf {
            pos: from,
            rot: upper,
        };
        joints[b] = Xf {
            pos: from + upper * Vec3::NEG_Z * UPPER,
            rot: lower,
        };
    }
    joints
}

/// The axis that makes a knee go up when it points along `d`.
fn hinge(d: Vec2) -> Vec3 {
    vec3(d.y, -d.x, 0.0)
}

/// Everything about a tarnback at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tarnback {
    pub pos: DVec2,
    pub yaw: f32,
    pub speed: f32,
    pub turn: f32,
    pub stride: f64,
    pub clock: f64,
    /// How far it has let itself down, from 0 to 1.
    pub down: f32,
    pub size: f32,
    pub seed: u32,
}

impl Tarnback {
    pub fn standing(pos: DVec2, yaw: f32, size: f32, seed: u32) -> Self {
        Self {
            pos,
            yaw,
            speed: 0.0,
            turn: 0.0,
            stride: seed as f64 * 0.37 % 1.0,
            clock: seed as f64 * 1.37 % 10_000.0,
            down: 0.0,
            size,
            seed,
        }
    }

    /// Go on for `dt` seconds, towards `yaw` and at `speed` in the end. One that is to `rest` stops first and then
    /// goes down.
    pub fn advance(&mut self, speed: f32, yaw: f32, rest: bool, dt: f32) {
        // It gets up before it walks.
        let speed = if rest || self.down > 0.05 { 0.0 } else { speed };
        self.speed += ((speed - self.speed) * 0.8).clamp(-0.35, 0.35) * dt;
        if speed == 0.0 && self.speed < 0.02 {
            self.speed = 0.0;
        }
        let down = if rest && self.speed == 0.0 { 1.0 } else { 0.0 };
        self.down += (down - self.down).clamp(-dt / 9.0, dt / 9.0);
        let most = 0.16 * smooth(0.0, 0.5, self.speed);
        let turn = (turned(self.yaw, yaw) * 0.5).clamp(-most, most);
        self.turn += (turn - self.turn) * (1.0 - (-dt / 0.9).exp());
        self.yaw = (self.yaw + self.turn * dt).rem_euclid(TAU);
        self.pos += DVec2::from_angle(self.yaw as f64) * (self.speed * dt) as f64;
        self.stride += (self.rate() * dt) as f64;
        self.clock += dt as f64;
    }

    fn drift(&self, k: u32, seconds: f64) -> f32 {
        let start = (self.seed.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B)) as f64;
        let t = self.clock / seconds + start % 1_000.0;
        ((t * 2.1).sin() * 0.6 + (t * 3.7 + 1.0).sin() * 0.4) as f32
    }
}

impl Gait for Tarnback {
    /// A wave from the back to the front, one side half a stride after the other.
    fn step(&self, k: usize) -> (i64, f32) {
        let s = self.stride + (k / 2) as f64 / 4.0 + 0.5 * (k % 2) as f64;
        (s.floor() as i64, (s - s.floor()) as f32)
    }

    fn stand(&self, k: usize, strides: f32) -> DVec2 {
        let time = strides / self.rate().max(0.1);
        let yaw = self.yaw + (self.turn * time).clamp(-0.6, 0.6);
        let foot = (hip(k).truncate() + side(k) * OUT) * self.size;
        let mid = Vec2::from_angle(0.5 * (self.yaw + yaw)) * (strides * STRIDE * self.size);
        self.pos + (mid + Vec2::from_angle(yaw).rotate(foot)).as_dvec2()
    }

    fn rate(&self) -> f32 {
        self.speed / (STRIDE * self.size)
    }

    fn speed(&self) -> f32 {
        self.speed
    }

    fn duty(&self) -> f32 {
        DUTY
    }

    fn most_behind(&self) -> f32 {
        (0.5 * DUTY * STRIDE + 0.3) * self.size
    }

    fn lift(&self) -> f32 {
        1.1 * self.size
    }

    fn hurry(&self) -> f32 {
        0.16
    }

    fn settles(&self) -> bool {
        self.down > 0.0
    }
}

/// Remembers where its feet stand, and how high and how level its shell is carried.
#[derive(Clone, Debug, Default)]
pub struct Treader {
    soles: Option<[Sole; LEGS]>,
    at: DVec2,
    /// Height in the middle, rise to the front and to the left.
    level: [f64; 3],
    /// Where feet came down, until someone takes them out.
    pub landed: Vec<DVec3>,
}

impl Treader {
    #[cfg(test)]
    pub(crate) fn foot(&self, k: usize) -> (DVec3, bool) {
        let s = self.soles.unwrap()[k];
        (s.on, s.air.is_none())
    }

    pub fn follow(&mut self, b: &Tarnback, ground: &impl Fn(DVec2) -> f32, dt: f32) -> Pose {
        if self.at.distance(b.pos) > 4.0 || dt > 0.5 {
            *self = Self::default();
        }
        self.at = b.pos;
        let fresh = self.soles.is_none();
        let was = self.soles.map(|s| s.map(|s| s.air.is_some()));
        let feet = tread(&mut self.soles, b, ground, dt);
        for (sole, was) in self.soles.iter().flatten().zip(was.iter().flatten()) {
            if *was && sole.air.is_none() {
                self.landed.push(sole.on);
            }
        }

        // A plane through the ground where its feet would stand.
        let own = |k: usize| hip(k).truncate() + side(k) * OUT;
        let (mut mean, mut fore, mut left) = (0.0, 0.0, 0.0);
        let (mut xx, mut yy) = (0.0, 0.0);
        for k in 0..LEGS {
            let (z, p) = (ground(b.stand(k, 0.0)) as f64, own(k).as_dvec2());
            mean += z / LEGS as f64;
            fore += z * p.x;
            left += z * p.y;
            xx += p.x * p.x;
            yy += p.y * p.y;
        }
        let under = ground(b.pos) as f64;
        // Never with its belly on a hump.
        let want = [mean.max(under - 0.8 * b.size as f64), fore / xx, left / yy];
        for (is, to) in self.level.iter_mut().zip(want) {
            *is += (to - *is)
                * if fresh {
                    1.0
                } else {
                    1.0 - (-dt / 0.5).exp() as f64
                };
        }
        self.solve(b, &feet)
    }

    fn solve(&self, b: &Tarnback, feet: &[DVec3; LEGS]) -> Pose {
        let s = b.size;
        let [mean, fore, left] = self.level;
        let origin = b.pos.extend(mean);
        let about = |x: f32, y: f32, z: f32| {
            Quat::from_rotation_z(z) * Quat::from_rotation_y(y) * Quat::from_rotation_x(x)
        };
        let moves = smooth(0.0, 0.5, b.speed);
        let down = smooth(0.0, 1.0, b.down);
        let beat = (b.stride * std::f64::consts::TAU) as f32;
        // It keeps its water level as far as it can.
        let share = 0.5 + 0.4 * down;
        let slope = [fore, left].map(|r| (r as f32 / s).atan() * share);
        let steep = (fore * fore + left * left).sqrt() as f32 / s;
        let breath = 0.03 * (b.clock * 0.7).sin() as f32;
        let high = HIGH
            + (DOWN - HIGH) * down
            + (1.6 * down - 1.2) * steep.min(0.5)
            + breath
            + 0.05 * moves * (2.0 * beat).cos();
        let shell = Xf {
            pos: Vec3::Z * high * s,
            rot: about(
                slope[1] + 0.014 * moves * beat.sin(),
                -slope[0] + 0.012 * moves * (beat + 1.0).cos(),
                b.yaw,
            ),
        };
        let on = |p: Xf, at: Vec3, turn: Quat| Xf {
            pos: p.pos + p.rot * at * s,
            rot: p.rot * turn,
        };
        let mut joints = [Xf::default(); JOINTS];
        joints[Part::Root as usize].rot = Quat::from_rotation_z(b.yaw);
        joints[Part::Shell as usize] = shell;
        // The head is drawn in under the rim when it is down.
        let look = 0.45 * b.drift(3, 9.0) * (1.0 - down);
        let nod = 0.12 * b.drift(2, 6.0) * (1.0 - down);
        let neck = on(
            shell,
            NECK - Vec3::X * 0.9 * down,
            about(0.0, nod - 0.25 * down, 0.8 * b.turn + 0.5 * look),
        );
        let head = on(
            neck,
            HEAD * (1.0 - 0.45 * down),
            about(0.0, 0.3 * down - nod, 0.8 * b.turn + 0.6 * look),
        );
        joints[Part::Neck as usize] = neck;
        joints[Part::Head as usize] = head;
        joints[Part::Tail as usize] = on(
            shell,
            TAIL,
            about(
                0.0,
                0.10 * b.drift(4, 5.0) + 0.25 * down,
                0.12 * b.drift(5, 4.0),
            ),
        );
        for (part, side) in [(Part::CombL, 1.0f32), (Part::CombR, -1.0)] {
            let k = 6 + part as u32;
            // They sweep to and fro, one against the other.
            let sweep = (b.clock as f32 * 0.8 + side * FRAC_PI_2).sin();
            joints[part as usize] = on(
                head,
                COMB * vec3(1.0, side, 1.0),
                about(
                    side * (0.10 + 0.05 * b.drift(k, 3.0) + 0.3 * down),
                    0.16 * sweep * (1.0 - down) + 1.25 * down,
                    0.0,
                ),
            );
        }
        for (k, foot) in feet.iter().enumerate() {
            let hip = on(shell, hip(k), Quat::IDENTITY);
            let to = (*foot - origin).as_vec3() + Vec3::Z * SOLE * s - hip.pos;
            // The knee goes up in the plane of the foot.
            let d = to
                .truncate()
                .normalize_or((shell.rot * side(k).extend(0.0)).truncate());
            let [upper, lower] = reach(to, UPPER * s, LOWER * s, hinge(d), -1.0);
            let [a, z] = leg(k);
            joints[a] = Xf {
                pos: hip.pos,
                rot: upper,
            };
            joints[z] = Xf {
                pos: hip.pos + upper * Vec3::NEG_Z * UPPER * s,
                rot: lower,
            };
        }
        Pose { origin, joints }
    }
}
