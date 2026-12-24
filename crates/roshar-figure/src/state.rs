//! What a figure does, how that goes on with time, and the targets its body moves to.

use std::f32::consts::TAU;

use glam::{DVec2, DVec3, Quat, Vec2, Vec2Swizzles, Vec3};

use crate::act::Act;
use crate::aloft;
use crate::gait::{Gait, flight, gait, sole, tipped, unbent};
use crate::skeleton::{BALL, Body, HEEL, Joint, THIGH};
use crate::solve::{Hold, Targets};

/// Where a figure looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    /// Where it goes, with small glances around while it stands.
    #[default]
    Ahead,
    At(DVec3),
}

/// All there is to know about a figure at a moment. The same state always gives the same pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub pos: DVec2,
    /// Heading in radians, from east towards north, and how fast it changes.
    pub yaw: f32,
    pub turn: f32,
    /// In the world, m/s, and how fast it changes.
    pub velocity: Vec2,
    pub accel: Vec2,
    /// The change of speed that the body leans against. It follows `accel` a little later.
    pub pull: Vec2,
    /// Strides made: a whole number whenever the left foot lands, a half more when the right one does.
    pub stride: f64,
    /// How far the figure steps though it hardly goes anywhere: to turn, or to bring its feet together. `0..1`
    pub stir: f32,
    /// The stride at which a figure that has stopped comes to rest.
    rest: Option<f64>,
    /// Rise of the ground ahead, metres per metre.
    pub grade: f32,
    pub look: Look,
    pub act: Act,
    /// How far it has sat down, `0..1`.
    pub sat: f32,
    /// Height of what it sits on above its feet, metres; 0 for the ground.
    pub seat: f32,
    /// How fast it goes up in a leap, m/s; negative while it falls. Whoever moves it sets this.
    pub rise: f32,
    /// How much air is under its feet, metres. Whoever moves it sets this too.
    pub below: f32,
    /// How far its legs have left the ground for a leap, `0..1`.
    pub air: f32,
    /// How far it flies rather than leaps, `0..1`.
    pub soar: f32,
    /// How far the whole body leans ahead and to its right in the air, radians.
    pub lean: f32,
    pub roll: f32,
    /// What is left of a hard landing: set to at most 1 when it comes down, it goes to 0 as the figure gets up.
    pub sunk: f32,
    /// Seconds; gives breath and glances.
    pub clock: f64,
    /// Sets the figure apart from others.
    pub seed: u32,
}

/// What a figure is to do next.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wish {
    /// In the world, m/s.
    pub velocity: Vec2,
    pub yaw: f32,
    pub look: Look,
    pub act: Act,
}

/// The moment of a stride at which a standing figure rests, both feet on the ground.
const REST: f64 = 0.12;

pub(crate) fn turned(from: f32, to: f32) -> f32 {
    (to - from + TAU / 2.0).rem_euclid(TAU) - TAU / 2.0
}

pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl State {
    /// Standing at `pos`, looking along `yaw`.
    pub fn standing(pos: DVec2, yaw: f32, seed: u32) -> Self {
        Self {
            pos,
            yaw,
            turn: 0.0,
            velocity: Vec2::ZERO,
            accel: Vec2::ZERO,
            pull: Vec2::ZERO,
            stride: REST,
            stir: 0.0,
            rest: Some(REST),
            grade: 0.0,
            look: Look::Ahead,
            act: Act::Nothing,
            sat: 0.0,
            seat: 0.0,
            rise: 0.0,
            below: 0.0,
            air: 0.0,
            soar: 0.0,
            lean: 0.0,
            roll: 0.0,
            sunk: 0.0,
            clock: seed as f64 * 1.37,
            seed,
        }
    }

    /// Going straight ahead at `speed`, at a share of its stride.
    pub fn going(pos: DVec2, yaw: f32, speed: f32, stride: f64, seed: u32) -> Self {
        Self {
            velocity: Vec2::from_angle(yaw) * speed,
            stride,
            rest: None,
            ..Self::standing(pos, yaw, seed)
        }
    }

    /// The gait for legs of the figure's length, in measures of the reference body.
    pub(crate) fn gait(&self, body: &Body) -> Gait {
        let v = self.velocity.length() / body.scale().sqrt();
        let g = gait(v, 0.0);
        // Steps to the side are short, or the feet would cross.
        let aside = (1.0 - self.forth().powi(2)).max(0.0);
        let short = aside * (1.0 - 0.36 / g.stride.max(0.36));
        let mut g = gait(v, (0.55 * self.grade.abs()).min(0.35).max(short));
        g.apart += 0.10 * aside + 0.03 * self.stir;
        g
    }

    /// Strides per second.
    pub(crate) fn rate(&self, body: &Body) -> f32 {
        (self.gait(body).rate / body.scale().sqrt()).max(1.35 * self.stir)
    }

    /// Where it goes: along its velocity, or ahead when it stands. Shorter than 1 while it turns back.
    pub(crate) fn way(&self) -> Vec2 {
        let ahead = Vec2::from_angle(self.yaw);
        let v = self.velocity.length();
        let k = smooth(0.02, 0.5, v);
        ahead * (1.0 - k) + self.velocity / v.max(1e-6) * k
    }

    /// Its velocity along the ground, up and down too.
    pub(crate) fn goes(&self) -> Vec3 {
        let up = self.grade * self.way().dot(self.velocity);
        self.velocity.extend(up)
    }

    /// Go on for `dt` seconds.
    pub fn advance(&mut self, body: &Body, wish: &Wish, ground: &impl Fn(DVec2) -> f32, dt: f32) {
        let ease = |time: f32| 1.0 - (-dt / time).exp();
        let before = self.velocity;
        let mut wish = *wish;
        // It has to come to rest to sit down, and to get up to go.
        let sits = wish.act == Act::Sit;
        let down = sits && self.velocity.length() < 0.05 && self.stir < 0.05;
        self.sat = (self.sat + if down { dt } else { -dt } / 1.5).clamp(0.0, 1.0);
        if sits || self.sat > 0.0 {
            wish.velocity = Vec2::ZERO;
        }
        if self.sat > 0.0 {
            (wish.act, wish.yaw) = (Act::Sit, self.yaw);
        }
        let leaps = wish.act.aloft();
        if self.sunk > 0.0 && !leaps {
            (wish.act, wish.velocity, wish.yaw) = (Act::Land, Vec2::ZERO, self.yaw);
        }
        self.air = (self.air + if leaps { dt / 0.18 } else { -dt / 0.14 }).clamp(0.0, 1.0);
        // Nobody sprints on a steep slope.
        let steep = (self.grade.abs() - 0.1).max(0.0);
        let most = 9.5 * body.scale().sqrt() / (1.0 + 5.0 * steep);
        let (most, push) = match wish.act {
            Act::Fly => (aloft::FASTEST, aloft::PUSH),
            _ => (most, 6.5),
        };
        let push = ((wish.velocity.clamp_length_max(most) - before) / 0.16).clamp_length_max(push);
        self.velocity += push * dt;
        if wish.velocity == Vec2::ZERO && self.velocity.length() < 0.02 {
            self.velocity = Vec2::ZERO;
        }
        self.accel += ((self.velocity - before) / dt.max(1e-4) - self.accel) * ease(0.07);
        self.pull += (self.accel - self.pull) * ease(0.11);
        let speed = self.velocity.length();
        let most = 3.4 / (1.0 + 0.25 * speed);
        let turn = (turned(self.yaw, wish.yaw) * 6.0).clamp(-most, most);
        self.turn += (turn - self.turn) * ease(0.09);
        self.yaw = (self.yaw + self.turn * dt).rem_euclid(TAU);
        self.pos += (self.velocity * dt).as_dvec2();

        // The ground ahead against the ground behind, over some steps of the way.
        let way = self.way().as_dvec2();
        let rise = (1..=6)
            .map(|k| {
                let d = way * (0.22 * k as f64);
                (ground(self.pos + d) - ground(self.pos - d)) / (0.44 * k as f32)
            })
            .sum::<f32>()
            / 6.0;
        self.grade += (rise.clamp(-0.8, 0.8) - self.grade) * ease(0.35);

        let moves = speed > 0.06 || self.turn.abs() > 0.12;
        if moves {
            self.rest = None;
        } else if self.rest.is_none() {
            // One step with each foot brings them together.
            let next = ((self.stride + 0.35 - REST) * 2.0).ceil() * 0.5 + REST;
            self.rest = Some(next + 0.5);
        }
        // Quick steps to turn, to turn back and to come to rest.
        let stirs = speed < 0.8
            && self
                .rest
                .map_or(self.turn.abs() > 0.12 || self.accel.length() > 0.8, |r| {
                    self.stride < r
                });
        self.stir += (stirs as u8 as f32 - self.stir) * ease(0.06);
        // Legs in the air wait for the ground. The one that is ahead lands first.
        if self.act.aloft() && !leaps {
            self.stride = match self.leads() {
                0 => self.stride.round(),
                _ => self.stride.floor() + 0.5,
            };
        } else if !leaps {
            self.stride += (self.rate(body) * dt) as f64;
        }
        if let Some(r) = self.rest {
            self.stride = self.stride.min(r);
        }
        if self.act.stagger() != wish.act.stagger() {
            // The feet have to go elsewhere.
            self.rest = None;
        }
        self.look = wish.look;
        self.act = wish.act;
        self.tilt(dt);
        self.clock += dt as f64;
    }

    /// Slow, smooth and never quite the same: about `-1..1`, changing over `seconds`.
    pub(crate) fn drift(&self, k: u32, seconds: f64) -> f32 {
        let start = (self.seed.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B)) as f64;
        let t = self.clock / seconds + (start % 1_000.0);
        ((t * 2.1).sin() * 0.5 + (t * 3.37 + 1.0).sin() * 0.32 + (t * 5.93 + 2.0).sin() * 0.18)
            as f32
    }
}

/// A place where a foot stands: on the ground under the ankle.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Print {
    pub at: DVec3,
    pub yaw: f32,
    /// Turns the flat foot onto the slope.
    pub slope: Quat,
}

impl Print {
    /// A foot set down near `xy`, but not over an edge.
    pub fn place(xy: DVec2, yaw: f32, scale: f32, ground: &impl Fn(DVec2) -> f32) -> Self {
        let ahead = Vec2::from_angle(yaw).as_dvec2();
        // Of the ground under heel and ball: height under the ankle, rise ahead, and how uneven it is.
        let read = |xy: DVec2| {
            let h = |x: f32| ground(xy + ahead * (x * scale) as f64);
            let (heel, mid, ball) = (h(HEEL), h(0.5 * (HEEL + BALL)), h(BALL));
            let rise = (ball - heel) / ((BALL - HEEL) * scale);
            let z = heel - rise * HEEL * scale;
            (
                z,
                rise,
                (mid - 0.5 * (heel + ball)).abs() + 0.2 * (rise.abs() - 0.7).max(0.0),
            )
        };
        let mut best = (f32::MAX, DVec2::ZERO, 0.0, 0.0);
        for k in [0i32, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5] {
            let shift = ahead * (0.035 * scale * k as f32) as f64;
            let (z, rise, rough) = read(xy + shift);
            let cost = rough + 0.0005 * k.abs() as f32;
            if cost < best.0 {
                best = (cost, shift, z, rise);
            }
            if cost < 0.012 {
                break;
            }
        }
        let (_, shift, z, rise) = best;
        let xy = xy + shift;
        let side = ahead.perp() * (0.035 * scale) as f64;
        let across = (ground(xy + side) - ground(xy - side)) / (0.07 * scale);
        let slope = Quat::from_rotation_y(-rise.clamp(-0.8, 0.8).atan())
            * Quat::from_rotation_x(across.clamp(-0.3, 0.3).atan());
        Self {
            at: xy.extend(z as f64),
            yaw,
            slope,
        }
    }

    /// The ankle and the foot over this place when the foot is tipped.
    fn foot(&self, pitch: f32, scale: f32) -> (DVec3, Quat) {
        let on = Quat::from_rotation_z(self.yaw) * self.slope;
        let t = tipped(pitch) * scale;
        let ankle = self.at + (on * Vec3::new(t.x, 0.0, t.y)).as_dvec3();
        (ankle, on)
    }
}

/// A foot at a moment.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Foot {
    pub ankle: DVec3,
    /// How it lies on the ground, and how far its toes point up from there.
    pub on: Quat,
    pub pitch: f32,
    /// How far the toes bend up.
    pub toes: f32,
    /// How much of the body's weight must be able to rest on it, `0..1`.
    pub weight: f32,
    /// The ground as this foot tells it.
    pub ground: f64,
    /// Where the ankle will be when it next lands or leaves, moved to where the body is now, and how soon that matters,
    /// `0..1`.
    pub lands: DVec3,
    pub soon: f32,
}

impl Foot {
    pub fn rot(&self) -> Quat {
        self.on * Quat::from_rotation_y(-self.pitch)
    }

    /// The foot rolled further forward, over its heel and then over its ball.
    pub fn rolled(&self, by: f32, scale: f32) -> Self {
        let pitch = self.pitch - by;
        let way = (tipped(pitch) - tipped(self.pitch)) * scale;
        Self {
            ankle: self.ankle + (self.on * Vec3::new(way.x, 0.0, way.y)).as_dvec3(),
            pitch,
            toes: self.toes + (-pitch).max(0.0) - (-self.pitch).max(0.0),
            ..*self
        }
    }
}

impl State {
    /// The foot that is ahead: the left one around the moment when it lands.
    fn leads(&self) -> usize {
        ((self.stride * std::f64::consts::TAU).cos() < 0.0) as usize
    }

    /// The feet as they are in the air, as far as it has begun.
    pub(crate) fn lifted(&self, feet: [Foot; 2], body: &Body) -> [Foot; 2] {
        if self.air <= 0.0 {
            return feet;
        }
        let (s, up) = (body.scale(), smooth(0.0, 1.0, self.air));
        let facing = Quat::from_rotation_z(self.yaw);
        let first = self.leads();
        std::array::from_fn(|k| {
            let (f, side) = (feet[k], [1.0f32, -1.0][k]);
            let (to, pitch) = self.dangles(side, k == first);
            let hangs = self.pos.extend(f.ground) + (facing * to * s).as_dvec3();
            let less = 1.0 - up;
            Foot {
                ankle: f.ankle.lerp(hangs, up as f64),
                on: f.on.slerp(facing, up),
                pitch: f.pitch * less + pitch * up,
                toes: f.toes * less,
                weight: f.weight * less,
                lands: f.lands.lerp(hangs, up as f64),
                soon: f.soon * less,
                ..f
            }
        })
    }
}

/// One foot's part in the stride.
pub(crate) struct Step {
    /// Strides of this foot, and how far into the current one it is.
    pub count: i64,
    pub phase: f32,
    /// 1 for the left foot and -1 for the right.
    pub side: f32,
}

impl State {
    /// How many steps it has taken: each time this grows, a foot comes down.
    pub fn footfalls(&self) -> i64 {
        self.step(0).count + self.step(1).count
    }

    pub(crate) fn step(&self, k: usize) -> Step {
        let s = self.stride + 0.5 * k as f64;
        Step {
            count: s.floor() as i64,
            phase: (s - s.floor()) as f32,
            side: [1.0, -1.0][k],
        }
    }

    /// Where a foot lands after another `strides` of its strides, in metres ahead and with the heading of then.
    pub(crate) fn landing(&self, body: &Body, g: &Gait, side: f32, strides: f32) -> (DVec2, f32) {
        let s = body.scale();
        let time = strides / self.rate(body).max(0.2);
        let yaw = self.yaw + (self.turn * time).clamp(-1.2, 1.2);
        let ahead = self.velocity * time + self.way() * (g.landing() * s);
        let aside = Vec2::from_angle(yaw).perp() * (side * g.apart * body.build * s)
            + Vec2::from_angle(yaw) * (side * 0.5 * self.act.stagger() * s);
        (
            self.pos + (ahead + aside).as_dvec2(),
            yaw + side * g.toe_out,
        )
    }

    /// Going backwards the foot lands on its toes and leaves from its heel.
    fn forth(&self) -> f32 {
        self.way().dot(Vec2::from_angle(self.yaw))
    }

    pub(crate) fn stand(&self, g: &Gait, u: f32, on: &Print, body: &Body) -> Foot {
        let pitch = g.stand_pitch(u) * self.forth();
        let s = body.scale();
        let (ankle, lies) = on.foot(pitch, s);
        // At the end of the stand the leg is at its longest, with the heel off the ground.
        let left = (1.0 - u) * g.duty / self.rate(body).max(0.2);
        let end = on.foot(g.stand_pitch(1.0) * self.forth(), s).0;
        Foot {
            ankle,
            on: lies,
            pitch,
            toes: (-pitch).max(0.0),
            weight: 1.0,
            ground: on.at.z,
            lands: end - (self.goes() * left - Vec3::Z * 0.06 * s).as_dvec3(),
            soon: smooth(0.3, 0.75, u),
        }
    }

    /// The foot at a share `u` of its way through the air, lifted by `raise` over what is in the way.
    pub(crate) fn fly(
        &self,
        g: &Gait,
        u: f32,
        from: &Print,
        to: &Print,
        raise: Vec2,
        body: &Body,
    ) -> Foot {
        let (s, forth) = (body.scale(), self.forth());
        let v = self.velocity.length() / s.sqrt();
        let stray = flight(v, g, u);
        let (push, strike) = (g.stand_pitch(1.0) * forth, g.stand_pitch(0.0) * forth);
        let (a, b) = (from.foot(push, s).0, to.foot(strike, s).0);
        let t = smooth(0.0, 1.0, u);
        let hill = (std::f32::consts::PI * u).sin().powi(2);
        let aside = Vec2::from_angle(self.yaw).perp();
        let out = (from.at - self.pos.extend(from.at.z)).truncate().as_vec2();
        let out =
            0.02 * hill * s * out.dot(aside).signum() * (out.dot(aside).abs() * 40.0).min(1.0);
        // Ahead of the even way or behind it, along the slope between the two places.
        let gap = to.at - from.at;
        let slope = gap.z / gap.truncate().length().max(0.2 * s as f64);
        let up = stray.x * s * (slope as f32).clamp(-1.0, 1.0)
            + stray.y * s
            + 0.045 * s * hill * self.stir
            + raise.lerp(raise.yx(), t).x * over(u);
        let ahead = self.way() * (stray.x * s);
        let ankle = a.lerp(b, u as f64) + (ahead + aside * out).extend(up).as_dvec3();
        let left = (1.0 - u) * (1.0 - g.duty) / self.rate(body).max(0.2);
        let on = Quat::from_rotation_z(from.yaw + turned(from.yaw, to.yaw) * t)
            * from.slope.slerp(to.slope, t);
        Foot {
            ankle,
            on,
            pitch: stray.z * forth,
            toes: (-push).max(0.0) * unbent(u),
            weight: (1.0 - smooth(0.0, 0.3, u)).max(smooth(0.86, 1.0, u)),
            ground: from.at.z + (to.at.z - from.at.z) * t as f64,
            lands: b - (self.goes() * left).as_dvec3(),
            soon: smooth(0.15, 0.6, u),
        }
    }

    /// How much higher the foot must go on the first and on the second half of its way to clear the ground.
    pub(crate) fn raise(
        &self,
        g: &Gait,
        from: &Print,
        to: &Print,
        body: &Body,
        ground: &impl Fn(DVec2) -> f32,
    ) -> Vec2 {
        let s = body.scale();
        let mut raise = Vec2::ZERO;
        // A runner's toes count as straight, which lifts the foot as soon as it has pushed off.
        let walks = 1.0 - smooth(1.7, 2.8, self.velocity.length() / s.sqrt());
        for k in 1..24 {
            let u = k as f32 / 24.0;
            let f = self.fly(g, u, from, to, Vec2::ZERO, body);
            let lack = sole(f.toes * walks).map(|p| {
                let p = f.ankle + (f.rot() * Vec3::new(p.x, 0.0, p.y) * s).as_dvec3();
                (ground(p.truncate()) as f64 - p.z) as f32 + 0.014 * s * (4.0 * u * (1.0 - u))
            });
            let lack = lack.into_iter().fold(0.0, f32::max) / over(u).max(0.5);
            if u < 0.6 {
                raise.x = raise.x.max(lack);
            }
            if u > 0.4 {
                raise.y = raise.y.max(lack);
            }
        }
        raise.min(Vec2::splat(0.4 * s))
    }
}

/// Rises soon and falls late.
fn over(u: f32) -> f32 {
    1.0 - (2.0 * u - 1.0).powi(6)
}

/// Both feet, as if the figure had always moved as it does now.
pub(crate) fn steps(state: &State, body: &Body, ground: &impl Fn(DVec2) -> f32) -> [Foot; 2] {
    let g = state.gait(body);
    [0, 1].map(|k| {
        let step = state.step(k);
        let place = |strides: f32| {
            let (xy, yaw) = state.landing(body, &g, step.side, strides);
            Print::place(xy, yaw, body.scale(), ground)
        };
        let here = place(-step.phase);
        if step.phase < g.duty {
            return state.stand(&g, step.phase / g.duty, &here, body);
        }
        let next = place(1.0 - step.phase);
        let u = (step.phase - g.duty) / (1.0 - g.duty);
        let raise = state.raise(&g, &here, &next, body, ground);
        state.fly(&g, u, &here, &next, raise, body)
    })
}

/// Where the body should be over feet that are already placed.
pub(crate) fn targets(state: &State, body: &Body, feet: &[Foot; 2]) -> Targets {
    let g = state.gait(body);
    let s = body.scale();
    let phase = state.step(0).phase;
    let speed = state.velocity.length();
    let still = 1.0 - smooth(0.0, 0.9, speed);
    let trunk = g.trunk(phase);

    // Lean into changes of speed, and up a slope.
    let pull = Vec2::from_angle(-state.yaw).rotate(state.pull) / 9.81;
    let climb = state.grade.atan() * smooth(0.0, 1.0, speed) * state.forth();
    // Going down, the leg behind bends to let the other one reach.
    let run = smooth(2.5, 6.0, speed);
    let down = (0.8 - 0.35 * run) * climb.min(0.0)
        - (0.45 + 0.4 * run) * (climb - 0.2 * (1.0 - run)).max(0.0);
    let climb = if climb > 0.0 { 0.55 } else { 0.22 } * climb;
    let lean = g.lean * state.forth().max(-0.3) + 0.55 * pull.x.atan() + climb;
    let bank = -0.55 * pull.y.atan();
    // Weight goes from one foot to the other, and the hip above it out.
    let shift = 0.020 * still * state.drift(1, 5.0);
    let breath = (state.clock * std::f64::consts::TAU * 0.24).sin() as f32;
    let about = |x: f32, y: f32, z: f32| {
        Quat::from_rotation_z(z) * Quat::from_rotation_y(y) * Quat::from_rotation_x(x)
    };

    let list = trunk.list + bank * 0.4 + shift * 1.6;
    let pelvis_rot = about(list, lean * 0.35, trunk.twist);
    let slump = 0.012 * still * (1.0 + state.drift(2, 9.0));
    let spine = about(
        -trunk.list * 0.7 - shift * 1.2 + bank * 0.3,
        lean * 0.35 + slump,
        trunk.counter * 0.4,
    );
    let chest = about(
        -trunk.list * 0.3 - shift * 0.4 + bank * 0.3,
        lean * 0.30 - slump - 0.010 * breath,
        trunk.counter * 0.6,
    );

    // The head stays level and turns to what it looks at.
    let (yaw, pitch) = match state.look {
        Look::Ahead => {
            let glance = state.drift(3, 2.6) * smooth(0.15, 0.5, state.drift(4, 7.0).abs());
            (
                0.45 * still * glance + 0.12 * state.turn,
                0.06 * still * state.drift(5, 3.1),
            )
        }
        Look::At(p) => {
            let eye = state
                .pos
                .extend(feet[0].ground.midpoint(feet[1].ground) + 1.6 * s as f64);
            let d = (p - eye).as_vec3();
            let to = turned(state.yaw, d.truncate().to_angle());
            // What is behind cannot be seen; the head turns back as it goes there.
            let seen = 1.0 - smooth(1.9, 3.1, to.abs());
            let yaw = to.clamp(-1.3, 1.3) * seen;
            (
                yaw,
                d.z.atan2(d.truncate().length()).clamp(-0.7, 0.7) * seen,
            )
        }
    };
    let pitch = pitch - state.bow();
    let bent = pelvis_rot * spine * chest;
    let level = Quat::from_rotation_z(yaw) * Quat::from_rotation_y(-pitch + 0.25 * lean);
    let rest = bent.inverse() * level;
    let neck = Quat::IDENTITY.slerp(rest, 0.45);
    let head = neck.inverse() * rest;

    let hands = [0, 1].map(|k| {
        let side = [1.0f32, -1.0][k];
        let a = g.arm(state.step(k).phase);
        let (fwd, elbow) = (a.x + 0.02 * still * state.drift(6 + k as u32, 6.0), a.y);
        let out = Quat::from_rotation_x(side * a.z);
        let upper = out * Quat::from_rotation_y(-fwd);
        // Bent arms reach towards the middle.
        let inward = Quat::from_rotation_z(-side * 0.45 * smooth(0.3, 1.5, elbow));
        let fore = upper * inward * Quat::from_rotation_y(-elbow);
        let joint = upper * body.offset(Joint::ForearmL);
        let wrist = joint + fore * body.offset(Joint::HandL);
        // Hands come a little after the body.
        let late = Quat::from_rotation_z(-state.yaw) * state.pull.extend(0.0) * -0.007;
        Hold {
            wrist: wrist + late.clamp_length_max(0.06) * s,
            elbow: joint.normalize(),
            hand: Quat::from_rotation_y(-0.10) * Quat::from_rotation_x(-side * 0.05),
        }
    });
    let clavicles = [0, 1].map(|k| {
        let side = [1.0f32, -1.0][k];
        let swing = g.arm(state.step(k).phase).x;
        Quat::from_rotation_z(side * 0.12 * swing) * Quat::from_rotation_x(side * 0.012 * breath)
    });

    let mut out = Targets {
        ground: feet[0].ground.midpoint(feet[1].ground),
        pelvis: Vec3::new(
            -0.35 * THIGH * lean.sin() * s,
            (trunk.hips.x + shift) * s,
            (trunk.hips.y - 0.25 * shift.abs() + down * g.landing()) * s,
        ),
        pelvis_rot,
        spine,
        chest,
        neck,
        head,
        clavicles,
        hands,
        held: Quat::IDENTITY,
        slide: 0.0,
        grips: [0.0; 2],
        feet: *feet,
    };
    state.act_on(body, still, &mut out);
    out
}
