//! What a figure close by remembers from one frame to the next: where its feet stand, and what is left of a sudden change.

use glam::{DVec2, Quat, Vec2, Vec3, Vec3Swizzles};

use crate::act::Act;
use crate::skeleton::Body;
use crate::solve::{Hold, Level, Pose, Targets, soft_max, solve};
use crate::state::{Foot, Print, State, steps, targets, turned};

#[derive(Clone, Copy, Debug)]
struct Sole {
    /// Where the foot stands or stood last, and where it goes.
    on: Print,
    to: Print,
    raise: Vec2,
    count: i64,
    /// Share of its way through the air, while it flies.
    air: Option<f32>,
}

/// The rest of a change, going to nothing like a damped spring.
#[derive(Clone, Copy, Debug, Default)]
struct Left {
    off: Vec3,
    speed: Vec3,
}

impl Left {
    /// Gone within about a third of a second.
    const PULL: f32 = 15.0;

    fn step(&mut self, dt: f32) {
        let (x, v, w) = (self.off, self.speed, Self::PULL);
        let fall = (-w * dt).exp();
        let c = v + x * w;
        self.off = (x + c * dt) * fall;
        self.speed = (v - c * w * dt) * fall;
    }
}

/// Parts of the targets that ease: pelvis, wrists and elbows as places; then the turns of pelvis, spine, chest, neck, head,
/// clavicles, hands and what is held. The last place is how far that is moved along, and the grips.
const PLACES: usize = 6;
const TURNS: usize = 10;

#[derive(Clone, Copy, Debug)]
struct Parts {
    places: [Vec3; PLACES],
    turns: [Quat; TURNS],
}

impl Parts {
    fn of(t: &Targets) -> Self {
        let [l, r] = t.hands;
        let [cl, cr] = t.clavicles;
        Self {
            places: [
                t.pelvis,
                l.wrist,
                r.wrist,
                l.elbow,
                r.elbow,
                Vec3::new(t.slide, t.grips[0], t.grips[1]),
            ],
            turns: [
                t.pelvis_rot,
                t.spine,
                t.chest,
                t.neck,
                t.head,
                cl,
                cr,
                l.hand,
                r.hand,
                t.held,
            ],
        }
    }

    fn put(&self, t: &mut Targets) {
        let [pelvis, wl, wr, el, er, slide] = self.places;
        let [p, s, c, n, h, cl, cr, hl, hr, held] = self.turns;
        (t.held, t.slide, t.grips) = (held, slide.x, [slide.y, slide.z]);
        t.pelvis = pelvis;
        (t.pelvis_rot, t.spine, t.chest, t.neck, t.head) = (p, s, c, n, h);
        t.clavicles = [cl, cr];
        let hold = |wrist, elbow: Vec3, hand| Hold {
            wrist,
            elbow: elbow.normalize_or(Vec3::NEG_X),
            hand,
        };
        t.hands = [hold(wl, el, hl), hold(wr, er, hr)];
    }
}

/// The turn from `b` to `a` as an axis times its angle.
fn between(a: Quat, b: Quat) -> Vec3 {
    let d = a * b.inverse();
    let d = if d.w < 0.0 { -d } else { d };
    d.to_scaled_axis()
}

/// Remembers a figure from frame to frame. A new one, or one that lost sight of its figure, starts from the state.
#[derive(Clone, Debug, Default)]
pub struct Follower {
    soles: Option<[Sole; 2]>,
    at: DVec2,
    /// What the state asked for last time.
    asked: Option<Parts>,
    places: [Left; PLACES],
    turns: [Left; TURNS],
    /// How fast the parts were changing, if that is known.
    paces: [Option<Vec3>; PLACES + TURNS],
    level: Option<Level>,
    stride: f64,
    /// Whether it was in a leap, and how fast it went up.
    leapt: bool,
    rise: f32,
}

impl Follower {
    #[cfg(test)]
    pub(crate) fn stands(&self, k: usize) -> bool {
        self.soles.is_some_and(|s| s[k].air.is_none())
    }

    /// The pose `dt` seconds after the last one.
    pub fn follow(
        &mut self,
        state: &State,
        body: &Body,
        ground: &impl Fn(DVec2) -> f32,
        dt: f32,
    ) -> Pose {
        if self.at.distance(state.pos) > 1.5 + 12.0 * dt as f64 || dt > 0.5 {
            *self = Self::default();
        }
        self.at = state.pos;
        let leaps = state.act == Act::Leap;
        let feet = if leaps {
            self.soles = None;
            steps(state, body, ground)
        } else {
            self.feet(state, body, ground, dt)
        };
        let feet = state.lifted(feet, body);
        if let Some(level) = &mut self.level {
            // Up and down with the leap, and into the knees where it ends.
            level.at += (if leaps { state.rise * dt } else { 0.0 }) as f64;
            if self.leapt && !leaps {
                level.speed += (0.35 * self.rise).max(-3.0);
            }
        }
        (self.leapt, self.rise) = (leaps, state.rise);
        let mut t = targets(state, body, &feet);
        self.ease(&mut t, dt);
        for h in &mut t.hands {
            // A hand on its way up or down goes round in front of its shoulder, not through it.
            let near = (0.31 * body.scale()).powi(2) - h.wrist.yz().length_squared();
            let out = near.max(0.0).sqrt();
            h.wrist.x = soft_max(h.wrist.x, out, 0.03 * body.scale()).max(h.wrist.x);
        }
        self.stride = state.stride;
        solve(state, body, &t, Some((&mut self.level, dt)))
    }

    fn feet(
        &mut self,
        state: &State,
        body: &Body,
        ground: &impl Fn(DVec2) -> f32,
        dt: f32,
    ) -> [Foot; 2] {
        let g = state.gait(body);
        let place = |k: usize, strides: f32| {
            let (xy, yaw) = state.landing(body, &g, state.step(k).side, strides);
            Print::place(xy, yaw, body.scale(), ground)
        };
        let gone = (state.stride - self.stride) as f32;
        let Some(soles) = &mut self.soles else {
            self.soles = Some([0, 1].map(|k| {
                let step = state.step(k);
                let (on, to) = (place(k, -step.phase), place(k, 1.0 - step.phase));
                Sole {
                    on,
                    to,
                    raise: state.raise(&g, &on, &to, body, ground),
                    count: step.count,
                    air: (step.phase >= g.duty).then(|| (step.phase - g.duty) / (1.0 - g.duty)),
                }
            }));
            return steps(state, body, ground);
        };
        [0, 1].map(|k| {
            let (step, sole) = (state.step(k), &mut soles[k]);
            if step.count != sole.count {
                // Down where it was going.
                if sole.air.is_none() {
                    sole.to = place(k, -step.phase);
                }
                (sole.on, sole.count, sole.air) = (sole.to, step.count, None);
            }
            if step.phase < g.duty && sole.air.is_none() {
                return state.stand(&g, step.phase / g.duty, &sole.on, body);
            }
            // In the air. It comes down when the stride is full, however the gait changes on the way.
            let u = match sole.air {
                None => (step.phase - g.duty) / (1.0 - g.duty),
                Some(u) => u + (1.0 - u) * (gone / (1.0 - step.phase + gone)).clamp(0.0, 1.0),
            };
            let left = (1.0 - step.phase) / state.rate(body).max(0.2);
            let mut to = place(k, 1.0 - step.phase);
            if sole.air.replace(u).is_none() {
                sole.to = to;
                sole.raise = state.raise(&g, &sole.on, &to, body, ground);
            } else if u < 0.9 {
                // The goal moves as the figure turns or changes speed. Follow it without a jolt, and settle in time.
                let near = 1.0 - (-dt / (0.25 * left).max(0.01)).exp();
                let xy = sole.to.at.lerp(to.at, near as f64).truncate();
                let yaw = sole.to.yaw + turned(sole.to.yaw, to.yaw) * near;
                to = Print::place(xy, yaw, body.scale(), ground);
                // Ground can end in a step, the foot must not.
                to.at.z = sole.to.at.z + (to.at.z - sole.to.at.z) * near as f64;
                to.slope = sole.to.slope.slerp(to.slope, near);
                sole.to = to;
                let raise = state.raise(&g, &sole.on, &to, body, ground);
                sole.raise += (raise - sole.raise) * near;
            } else {
                // Onto the ground as it is there.
                let near = 1.0 - (-dt / (0.2 * left).max(0.004)).exp();
                let end = Print::place(sole.to.at.truncate(), sole.to.yaw, body.scale(), ground);
                sole.to.at = sole.to.at.lerp(end.at, near as f64);
                sole.to.slope = sole.to.slope.slerp(end.slope, near);
            }
            state.fly(&g, u, &sole.on, &sole.to, sole.raise, body)
        })
    }

    /// Let a jump in what the state asks for become a quick change.
    fn ease(&mut self, t: &mut Targets, dt: f32) {
        let now = Parts::of(t);
        if let Some(was) = self.asked {
            // A jump is what goes beyond the way it was already going, and beyond how fast limbs turn back.
            let much = 0.02 + 110.0 * dt * dt;
            let parts = self.places.iter_mut().chain(&mut self.turns);
            let went = (0..PLACES)
                .map(|k| now.places[k] - was.places[k])
                .chain((0..TURNS).map(|k| between(now.turns[k], was.turns[k])));
            for ((left, pace), went) in parts.zip(&mut self.paces).zip(went) {
                left.step(dt);
                let jump = pace.map_or(Vec3::ZERO, |p| p * dt - went);
                if jump.length() > much {
                    left.off += jump;
                    *pace = None;
                } else {
                    *pace = (dt > 0.0).then(|| went / dt);
                }
            }
        }
        self.asked = Some(now);
        let mut out = now;
        for (p, left) in out.places.iter_mut().zip(&self.places) {
            *p += left.off;
        }
        for (q, left) in out.turns.iter_mut().zip(&self.turns) {
            *q = (Quat::from_scaled_axis(left.off) * *q).normalize();
        }
        out.put(t);
    }
}
