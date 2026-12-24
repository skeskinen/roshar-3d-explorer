//! The bandback, a draught animal of our own: long and low, on six legs, and the cart it pulls.
//!
//! Feet stand still while they carry. The body goes over them and bends in turns, and the cart follows its shaft.

use std::f32::consts::{PI, TAU};

use glam::{DVec2, DVec3, Quat, Vec2, Vec3, vec3};

use crate::JOINTS;
use crate::solve::{Pose, Xf, reach};
use crate::state::{smooth, turned};

/// Joints of a beast, in the places of those of a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Part {
    Root,
    Middle,
    Fore,
    Rear,
    Head,
    Tail,
    /// Thigh and shin of the six legs: left and right, from the front to the back.
    Leg,
    /// The cart over its axle, and its wheels.
    Cart = 18,
    Wheels,
    Spare,
    FeelerL,
    FeelerR,
}

/// Thigh and shin of leg `k`: even ones are on the left.
pub const fn leg(k: usize) -> [usize; 2] {
    [Part::Leg as usize + 2 * k, Part::Leg as usize + 2 * k + 1]
}

/// Where a leg begins, for a beast of size 1.
pub fn hip(k: usize) -> Vec3 {
    let x = [0.98, 0.0, -0.98][k / 2];
    vec3(x, [0.36, -0.36][k % 2], 0.74)
}

pub const THIGH: f32 = 0.48;
pub const SHIN: f32 = 0.52;
/// How far a foot stands out from the hip.
const OUT: f32 = 0.24;
/// Share of the time that a foot carries.
const DUTY: f32 = 0.68;
/// Way of a full stride, metres.
const STRIDE: f32 = 1.15;
/// From the middle of the beast to where the shaft is tied, and from there to the axle.
const HITCH: f32 = 1.35;
pub const SHAFT: f32 = 2.35;
pub const WHEEL: f32 = 0.62;
/// Half the way between the wheels.
pub const TRACK: f32 = 0.82;

/// How far fore and aft a beast and its cart reach from its middle, for size 1.
pub const REACH: f32 = 5.0;

/// Everything about a beast at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beast {
    pub pos: DVec2,
    pub yaw: f32,
    pub speed: f32,
    pub turn: f32,
    pub stride: f64,
    pub clock: f64,
    /// Against one 1.45 m high.
    pub size: f32,
    /// Place of the axle and the way its wheels have rolled.
    pub cart: DVec2,
    pub rolled: f32,
    pub seed: u32,
}

impl Beast {
    pub fn standing(pos: DVec2, yaw: f32, size: f32, seed: u32) -> Self {
        let back = DVec2::from_angle(yaw as f64) * -((HITCH + SHAFT) * size) as f64;
        Self {
            pos,
            yaw,
            speed: 0.0,
            turn: 0.0,
            stride: seed as f64 * 0.37 % 1.0,
            clock: seed as f64 * 1.37,
            size,
            cart: pos + back,
            rolled: 0.0,
            seed,
        }
    }

    fn hitch(&self) -> DVec2 {
        // The rear swings out in a turn.
        let rear = DVec2::from_angle((self.yaw - self.bend()) as f64) * (HITCH - 0.5) as f64;
        let middle = DVec2::from_angle(self.yaw as f64) * 0.5;
        self.pos - (middle + rear) * self.size as f64
    }

    /// How far fore and rear turn against the middle.
    fn bend(&self) -> f32 {
        (0.55 * self.turn).clamp(-0.32, 0.32)
    }

    /// Direction of the cart.
    pub fn cart_yaw(&self) -> f32 {
        (self.hitch() - self.cart).as_vec2().to_angle()
    }

    fn rate(&self) -> f32 {
        self.speed / (STRIDE * self.size)
    }

    /// Go on for `dt` seconds, towards `yaw` and at `speed` in the end.
    pub fn advance(&mut self, speed: f32, yaw: f32, dt: f32) {
        self.speed += ((speed - self.speed) * 2.0).clamp(-0.7, 0.7) * dt;
        if speed == 0.0 && self.speed < 0.02 {
            self.speed = 0.0;
        }
        // It can only turn as it walks.
        let most = 0.42 * smooth(0.0, 0.5, self.speed);
        let turn = (turned(self.yaw, yaw) * 1.2).clamp(-most, most);
        self.turn += (turn - self.turn) * (1.0 - (-dt / 0.5).exp());
        self.yaw = (self.yaw + self.turn * dt).rem_euclid(TAU);
        self.pos += DVec2::from_angle(self.yaw as f64) * (self.speed * dt) as f64;
        self.stride += (self.rate() * dt) as f64;
        self.clock += dt as f64;

        // Wheels go where they point.
        let way = DVec2::from_angle(self.cart_yaw() as f64);
        let shaft = (SHAFT * self.size) as f64;
        let gone = self.hitch() - way * shaft - self.cart;
        self.rolled += gone.dot(way) as f32 / (WHEEL * self.size);
        self.cart += way * gone.dot(way);
        self.cart = self.hitch() - (self.hitch() - self.cart).normalize_or(way) * shaft;
    }

    fn drift(&self, k: u32, seconds: f64) -> f32 {
        let start = (self.seed.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B)) as f64;
        let t = self.clock / seconds + start % 1_000.0;
        ((t * 2.1).sin() * 0.6 + (t * 3.7 + 1.0).sin() * 0.4) as f32
    }

    /// Phase of a leg: a wave that runs from the back to the front, one side half a stride after the other.
    fn step(&self, k: usize) -> (i64, f32) {
        let s = self.stride + (k / 2) as f64 / 3.0 + 0.5 * (k % 2) as f64;
        (s.floor() as i64, (s - s.floor()) as f32)
    }

    /// Where a foot stands when it is `strides` of a stride past the middle of its stand.
    fn stand(&self, k: usize, strides: f32) -> DVec2 {
        let time = strides / self.rate().max(0.3);
        let yaw = self.yaw + (self.turn * time).clamp(-0.6, 0.6);
        let h = hip(k);
        let foot = Vec2::new(h.x, h.y + OUT * h.y.signum()) * self.size;
        // Fore and rear are turned against the middle.
        let part = yaw + self.bend() * h.x.signum() * (h.x.abs() > 0.1) as u8 as f32;
        let mid = Vec2::from_angle(0.5 * (self.yaw + yaw)) * (strides * STRIDE * self.size);
        self.pos + (mid + Vec2::from_angle(part).rotate(foot)).as_dvec2()
    }
}

#[derive(Clone, Copy, Debug)]
struct Sole {
    on: DVec3,
    to: DVec3,
    /// Share of its way through the air.
    air: Option<f32>,
    count: i64,
}

/// Remembers where the feet of a beast stand, and how high its body is carried.
#[derive(Clone, Debug, Default)]
pub struct Treader {
    soles: Option<[Sole; 6]>,
    at: DVec2,
    /// Heights under fore, middle and rear, the lean to the side, and height and lean of the cart.
    level: [f64; 6],
}

impl Treader {
    #[cfg(test)]
    pub(crate) fn foot(&self, k: usize) -> (DVec3, bool) {
        let s = self.soles.unwrap()[k];
        (s.on, s.air.is_none())
    }

    pub fn follow(&mut self, b: &Beast, ground: &impl Fn(DVec2) -> f32, dt: f32) -> Pose {
        if self.at.distance(b.pos) > 2.0 || dt > 0.5 {
            *self = Self::default();
        }
        self.at = b.pos;
        let s = b.size;
        let put = |xy: DVec2| xy.extend(ground(xy) as f64);
        let fresh = self.soles.is_none();
        let soles = self.soles.get_or_insert_with(|| {
            std::array::from_fn(|k| {
                let (count, phase) = b.step(k);
                Sole {
                    on: put(b.stand(k, DUTY * 0.5 - phase.min(DUTY))),
                    to: put(b.stand(k, 1.0 + DUTY * 0.5 - phase)),
                    air: (phase >= DUTY).then(|| (phase - DUTY) / (1.0 - DUTY)),
                    // One that stands may still go up in this stride.
                    count: if phase >= DUTY { count } else { count - 1 },
                }
            })
        });
        let rate = b.rate();
        let feet: [DVec3; 6] = std::array::from_fn(|k| {
            let (count, phase) = b.step(k);
            let sole = &mut soles[k];
            let behind = (b.stand(k, 0.0) - sole.on.truncate()).as_vec2();
            let late = behind.length() > (0.5 * DUTY * STRIDE + 0.07) * s;
            let due = phase >= DUTY && count > sole.count;
            if sole.air.is_none() && (due || late) && b.speed > 0.0 {
                (sole.air, sole.count) = (Some(0.0), count);
                sole.to = sole.on;
            }
            let Some(u) = &mut sole.air else {
                return sole.on;
            };
            // It comes down in time, also when the beast stops.
            *u += dt * rate.max(0.7) / (1.0 - DUTY);
            if *u >= 1.0 {
                (sole.on, sole.air) = (sole.to, None);
                return sole.on;
            }
            let u = *u;
            if u < 0.85 {
                // To where it will be in the middle of its stand.
                let lands = phase + (1.0 - u) * (1.0 - DUTY);
                let lifts = (lands - DUTY).floor() + 1.0 + DUTY;
                let left = 0.5 * (lands + lifts) - phase;
                sole.to = put(b.stand(k, left * smooth(0.0, 0.35, b.speed)));
            }
            let t = smooth(0.0, 1.0, u);
            let up = (PI * u).sin().powi(2) * 0.17 * s;
            sole.on.lerp(sole.to, t as f64) + DVec3::Z * up as f64
        });

        // The body goes evenly over uneven ground.
        let row = |i: usize| {
            let [l, r] = [2 * i, 2 * i + 1].map(|k| ground(b.stand(k, 0.0)) as f64);
            (0.5 * (l + r), l - r)
        };
        let [fore, middle, rear] = [row(0), row(1), row(2)];
        let cart_yaw = b.cart_yaw();
        let out = DVec2::from_angle(cart_yaw as f64).perp() * (TRACK * s) as f64;
        let wheels = [b.cart + out, b.cart - out].map(|p| ground(p) as f64);
        let want = [
            fore.0,
            middle.0,
            rear.0,
            (fore.1 + middle.1 + rear.1) / 3.0,
            0.5 * (wheels[0] + wheels[1]),
            wheels[0] - wheels[1],
        ];
        for (k, (is, to)) in self.level.iter_mut().zip(want).enumerate() {
            // Wheels have no springs.
            let time = if k < 4 { 0.12 } else { 0.05 };
            *is += (to - *is)
                * if fresh {
                    1.0
                } else {
                    1.0 - (-dt / time).exp() as f64
                };
        }
        self.solve(b, &feet)
    }

    fn solve(&self, b: &Beast, feet: &[DVec3; 6]) -> Pose {
        let s = b.size;
        let [fore, middle, rear, lean, cart, cart_lean] = self.level;
        let origin = b.pos.extend(middle);
        let mut joints = [Xf::default(); JOINTS];
        let still = 1.0 - smooth(0.0, 0.4, b.speed);
        let beat = (b.stride * std::f64::consts::TAU) as f32;
        let about = |x: f32, y: f32, z: f32| {
            Quat::from_rotation_z(z) * Quat::from_rotation_y(y) * Quat::from_rotation_x(x)
        };
        let moves = 1.0 - still;
        let breath = 0.008 * (b.clock * 1.3).sin() as f32;
        let roll = (lean as f32 / (1.2 * s)).atan() * 0.9 + 0.020 * moves * beat.sin();
        let rise = |a: f64, b: f64, m: f32| ((a - b) as f32 / m).atan();
        // Up is a turn against `y`.
        let pitch = -rise(fore, rear, 1.96 * s);
        // Lower on a slope, to reach farther.
        let low = 0.22 * (pitch * pitch + roll * roll).sqrt().min(0.3);
        let bob = -low + 0.012 * moves * (2.0 * beat).cos();
        joints[Part::Root as usize] = Xf {
            pos: Vec3::ZERO,
            rot: Quat::from_rotation_z(b.yaw),
        };
        let mid = Xf {
            pos: Vec3::Z * (0.80 + bob + breath * 0.4) * s,
            rot: about(roll, pitch, b.yaw),
        };
        joints[Part::Middle as usize] = mid;
        let on = |p: Xf, at: Vec3, turn: Quat| Xf {
            pos: p.pos + p.rot * at * s,
            rot: p.rot * turn,
        };
        let sway = 0.035 * moves * beat.sin();
        let front = -rise(fore, middle, 0.98 * s) - pitch;
        let back = -rise(middle, rear, 0.98 * s) - pitch;
        let fore = on(
            mid,
            vec3(0.50, 0.0, 0.0),
            about(0.0, front, b.bend() + sway),
        );
        let rear = on(
            mid,
            vec3(-0.50, 0.0, 0.0),
            about(0.0, back, sway - b.bend()),
        );
        joints[Part::Fore as usize] = fore;
        joints[Part::Rear as usize] = rear;
        // Looks about, and grazes for a while when it stands.
        let grazes = still * smooth(0.0, 0.4, b.drift(1, 9.0));
        let nod = 0.05 * moves * (2.0 * beat + 0.8).sin() + 0.10 * b.drift(2, 3.0);
        let head = on(
            fore,
            vec3(1.02, 0.0, -0.12),
            about(
                0.0,
                nod + 0.38 * grazes,
                0.8 * b.bend() + 0.22 * b.drift(3, 4.0) * (0.4 + 0.6 * still),
            ),
        );
        joints[Part::Head as usize] = head;
        joints[Part::Tail as usize] = on(
            rear,
            vec3(-0.98, 0.0, -0.02),
            about(0.0, 0.10 * b.drift(4, 2.0), 0.16 * b.drift(5, 1.6)),
        );
        for (part, side) in [(Part::FeelerL, 1.0f32), (Part::FeelerR, -1.0)] {
            let k = 6 + part as u32;
            joints[part as usize] = on(
                head,
                vec3(0.34, side * 0.17, 0.10),
                about(
                    0.0,
                    0.22 * b.drift(k, 0.9) - 0.3 * grazes,
                    0.25 * b.drift(k + 9, 1.2),
                ),
            );
        }
        for (k, foot) in feet.iter().enumerate() {
            let part = [fore, mid, rear][k / 2];
            let own = hip(k) - vec3([0.50, 0.0, -0.50][k / 2], 0.0, 0.80);
            let hip = on(part, own, Quat::IDENTITY);
            // Knees go out.
            let to = (*foot - origin).as_vec3() + Vec3::Z * 0.06 * s - hip.pos;
            let side = [1.0f32, -1.0][k % 2];
            let hinge = part.rot * Vec3::X;
            let [upper, lower] = reach(to, THIGH * s, SHIN * s, hinge, -side);
            let knee = hip.pos + upper * Vec3::NEG_Z * THIGH * s;
            let [a, z] = leg(k);
            joints[a] = Xf {
                pos: hip.pos,
                rot: upper,
            };
            joints[z] = Xf {
                pos: knee,
                rot: lower,
            };
        }
        // The shaft is held at the height of the rear.
        let axle = b.cart.extend(cart + (WHEEL * s) as f64);
        let tied = rear.pos + rear.rot * vec3(HITCH - 0.5, 0.0, 0.12) * vec3(-s, s, -s);
        let shaft = tied - (axle - origin).as_vec3();
        let up = shaft.z.atan2(shaft.truncate().length());
        let tilt = (cart_lean as f32 / (2.0 * TRACK * s)).atan();
        let cart = Xf {
            pos: (axle - origin).as_vec3(),
            rot: about(tilt, -up, b.cart_yaw()),
        };
        joints[Part::Cart as usize] = cart;
        joints[Part::Wheels as usize] = Xf {
            pos: cart.pos,
            rot: cart.rot * Quat::from_rotation_y(b.rolled),
        };
        joints[Part::Spare as usize] = joints[Part::Root as usize];
        Pose { origin, joints }
    }
}
