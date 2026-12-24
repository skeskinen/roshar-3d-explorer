//! Walking, jogging and sprinting on a reference body: what repeats with every stride.
//!
//! The joint angles are our own, drawn after the general shape such curves have in textbooks. They are not measured;
//! tables made from open recordings can take their place (see `docs/characters.md`).

use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use glam::{Vec2, Vec3};

use crate::skeleton::{ANKLE, BALL, HEEL, SHIN, THIGH};

/// Speeds of the three cycles, m/s.
pub(crate) const SPEEDS: [f32; 3] = [1.4, 3.6, 9.5];

/// Angles in degrees over a stride, from the moment the foot lands: how far the thigh leans forward from the
/// vertical, how much the knee is bent, and how far the ankle bends the toes up.
struct Angles {
    thigh: [f32; 16],
    knee: [f32; 16],
    ankle: [f32; 16],
}

const ANGLES: [Angles; 3] = [
    Angles {
        thigh: [
            25., 24., 20., 14., 8., 2., -4., -8., -11., -10., -3., 8., 19., 27., 31., 29.,
        ],
        knee: [
            4., 12., 18., 17., 12., 8., 5., 7., 14., 28., 45., 59., 60., 47., 24., 6.,
        ],
        ankle: [
            0., -5., -1., 3., 6., 8., 10., 10., 4., -9., -19., -12., -4., 0., 1., 1.,
        ],
    },
    Angles {
        thigh: [
            28., 28., 23., 14., 3., -8., -15., -15., -7., 6., 20., 32., 39., 39., 35., 30.,
        ],
        knee: [
            18., 32., 42., 41., 33., 23., 20., 32., 53., 75., 90., 93., 80., 57., 32., 17.,
        ],
        ankle: [
            6., 12., 20., 24., 19., 2., -18., -22., -15., -7., 0., 3., 5., 6., 6., 6.,
        ],
    },
    Angles {
        thigh: [
            30., 15., -2., -18., -25., -22., -12., 3., 20., 38., 55., 66., 68., 62., 50., 39.,
        ],
        knee: [
            22., 32., 33., 24., 20., 45., 82., 112., 126., 122., 107., 90., 70., 46., 25., 16.,
        ],
        ankle: [
            -8., 10., 18., 2., -24., -26., -18., -8., 0., 5., 7., 6., 3., 0., -4., -7.,
        ],
    },
];

/// Something that swings once (or twice) per stride: the parts along cosine and sine of the phase.
type Swing = Vec2;

fn swing(amount: f32, peak: f32, times: f32) -> Swing {
    amount * Vec2::from_angle(TAU * times * peak)
}

fn at(s: Swing, phase: f32, times: f32) -> f32 {
    s.dot(Vec2::from_angle(TAU * times * phase))
}

/// All that depends on the speed alone. Lengths in metres and angles in radians.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Gait {
    /// Strides per second and metres per stride.
    pub rate: f32,
    pub stride: f32,
    /// Share of the stride that a foot stands on the ground.
    pub duty: f32,
    /// Where the middle of a foot's stand lies ahead of the hips.
    centre: f32,
    /// Height of the hips, and how they go up and down twice a stride.
    hips: f32,
    bob: Swing,
    /// Once a stride, for the left side: hips to the left, turned to the left, raised on the left.
    sway: Swing,
    twist: Swing,
    list: Swing,
    /// How far the shoulders turn against the hips, as a share of `twist`.
    counter: f32,
    pub lean: f32,
    /// Forward angle of the upper arm, its swing, the bend of the elbow and how it follows the swing.
    arm: f32,
    arm_swing: f32,
    elbow: f32,
    elbow_swing: f32,
    abduct: f32,
    /// Half the distance between the lines the feet follow, and how far they turn out.
    pub apart: f32,
    pub toe_out: f32,
    /// Toes up when the foot lands and down when it leaves, and when the heel comes off, as a share of the stand.
    strike: f32,
    push: f32,
    heel_off: f32,
}

/// Every number of a gait, to blend two of them.
macro_rules! mix {
    ($a:expr, $b:expr, $t:expr, $($f:ident)*) => { Gait { $($f: $a.$f + ($b.$f - $a.$f) * $t),* } };
}

impl Gait {
    fn mix(&self, b: &Gait, t: f32) -> Gait {
        mix!(self, b, t, rate stride duty centre hips bob sway twist list counter lean arm arm_swing elbow
            elbow_swing abduct apart toe_out strike push heel_off)
    }
}

/// Standing, walking, jogging and sprinting.
fn gaits() -> &'static [Gait; 4] {
    static G: OnceLock<[Gait; 4]> = OnceLock::new();
    G.get_or_init(|| {
        let r = f32::to_radians;
        [
            Gait {
                duty: 0.74,
                hips: 0.920,
                counter: 1.0,
                lean: r(1.0),
                arm: r(1.0),
                elbow: r(14.0),
                abduct: r(8.0),
                apart: 0.095,
                toe_out: r(11.0),
                heel_off: 0.6,
                ..Gait::default()
            },
            Gait {
                duty: 0.62,
                centre: -0.085,
                hips: 0.895,
                bob: swing(-0.020, 0.030, 2.0),
                sway: swing(0.022, 0.29, 1.0),
                twist: swing(-r(5.0), 0.0, 1.0),
                list: swing(r(3.5), 0.16, 1.0),
                counter: 1.7,
                lean: r(3.0),
                arm: r(-5.0),
                arm_swing: r(19.0),
                elbow: r(24.0),
                elbow_swing: r(10.0),
                abduct: r(6.0),
                apart: 0.052,
                toe_out: r(6.0),
                strike: r(21.0),
                push: r(66.0),
                heel_off: 0.52,
                ..Gait::default()
            },
            Gait {
                duty: 0.31,
                centre: -0.105,
                hips: 0.868,
                bob: swing(-0.040, 0.155, 2.0),
                sway: swing(0.010, 0.18, 1.0),
                twist: swing(-r(7.0), 0.02, 1.0),
                list: swing(r(4.0), 0.12, 1.0),
                counter: 2.4,
                lean: r(8.0),
                arm: r(-18.0),
                arm_swing: r(28.0),
                elbow: r(88.0),
                elbow_swing: r(10.0),
                abduct: r(11.0),
                apart: 0.030,
                toe_out: r(4.0),
                strike: r(12.0),
                push: r(56.0),
                heel_off: 0.42,
                ..Gait::default()
            },
            Gait {
                duty: 0.20,
                centre: -0.115,
                hips: 0.858,
                bob: swing(-0.026, 0.105, 2.0),
                sway: swing(0.004, 0.10, 1.0),
                twist: swing(-r(10.0), 0.02, 1.0),
                list: swing(r(3.0), 0.10, 1.0),
                counter: 2.3,
                lean: r(11.0),
                arm: r(-12.0),
                arm_swing: r(52.0),
                elbow: r(88.0),
                elbow_swing: r(24.0),
                abduct: r(9.0),
                apart: 0.022,
                toe_out: r(1.0),
                strike: r(-4.0),
                push: r(64.0),
                heel_off: 0.30,
                ..Gait::default()
            },
        ]
    })
}

/// Strides per second at some speeds of the reference body.
const RATES: [(f32, f32); 5] = [
    (1.4, 0.97),
    (2.2, 1.22),
    (3.6, 1.41),
    (6.0, 1.66),
    (9.5, 2.18),
];

fn rate(v: f32) -> f32 {
    let (v0, r0) = RATES[0];
    if v <= v0 {
        return r0 * (v / v0).max(0.0).sqrt();
    }
    let k = RATES
        .iter()
        .position(|r| v <= r.0)
        .unwrap_or(RATES.len() - 1);
    let ((a, ra), (b, rb)) = (RATES[k - 1], RATES[k]);
    ra + (rb - ra) * (v - a) / (b - a)
}

/// Which two of the four gaits a speed lies between, and how much of the second. Then how large the movements of a
/// slow walk are.
fn between(v: f32) -> (usize, f32) {
    if v < SPEEDS[0] {
        (0, (v / SPEEDS[0]).max(0.0).sqrt())
    } else if v < SPEEDS[1] {
        // Nobody walks much faster than 2 m/s.
        let t = ((v - 1.7) / 1.1).clamp(0.0, 1.0);
        (1, t * t * (3.0 - 2.0 * t))
    } else {
        (
            2,
            ((v - SPEEDS[1]) / (SPEEDS[2] - SPEEDS[1])).clamp(0.0, 1.0),
        )
    }
}

/// The gait of the reference body at `v` m/s. `shorten` takes a share off its strides, for slopes.
pub(crate) fn gait(v: f32, shorten: f32) -> Gait {
    let (k, t) = between(v);
    let mut g = gaits()[k].mix(&gaits()[k + 1], t);
    g.rate = rate(v) / (1.0 - shorten);
    g.stride = if v > 1e-6 { v / g.rate } else { 0.0 };
    g
}

/// Length of one stride of a figure with legs `scale` times as long as the reference body's. Movements of bodies of
/// different size look alike when the square of the speed grows with the size.
pub fn stride_length(speed: f32, scale: f32) -> f32 {
    gait(speed / scale.sqrt(), 0.0).stride * scale
}

/// The trunk at a moment of the stride, from the left foot's landing.
pub(crate) struct Trunk {
    /// Hips: to the left, and up from the ground.
    pub hips: Vec2,
    pub twist: f32,
    pub list: f32,
    /// How far the chest turns against the hips.
    pub counter: f32,
}

impl Gait {
    pub fn trunk(&self, phase: f32) -> Trunk {
        let twist = at(self.twist, phase, 1.0);
        Trunk {
            hips: Vec2::new(
                at(self.sway, phase, 1.0),
                self.hips + at(self.bob, phase, 2.0),
            ),
            twist,
            list: at(self.list, phase, 1.0),
            counter: -twist * self.counter,
        }
    }

    /// Forward angle of the upper arm, bend of the elbow and angle away from the body, for the arm on the side of the
    /// foot whose phase is given. It is farthest back when that foot lands.
    pub fn arm(&self, phase: f32) -> Vec3 {
        let s = -(TAU * (phase - 0.02)).cos();
        Vec3::new(
            self.arm + self.arm_swing * s,
            self.elbow + self.elbow_swing * s,
            self.abduct,
        )
    }

    /// Ahead of the hips, where a foot stands when it lands.
    pub fn landing(&self) -> f32 {
        self.centre + 0.5 * self.stride * self.duty
    }

    /// Toes up (positive) or heel up (negative) at a share of the stand.
    pub fn stand_pitch(&self, u: f32) -> f32 {
        let down = (1.0 - u / 0.2).max(0.0);
        let up = ((u - self.heel_off) / (1.0 - self.heel_off)).max(0.0);
        self.strike * down * down * (3.0 - 2.0 * down) - self.push * up.powf(1.7)
    }
}

/// Where the ankle is over the flat foot's place on the ground when the foot is tipped, ahead and up. The foot turns
/// on its heel or on its ball.
pub(crate) fn tipped(pitch: f32) -> Vec2 {
    let pivot = Vec2::new(if pitch > 0.0 { HEEL } else { BALL }, 0.0);
    pivot + Vec2::from_angle(pitch).rotate(Vec2::new(0.0, ANKLE) - pivot)
}

/// Points under the foot that must not go into the ground, in its frame from the ankle: heel, ball and the tip of the
/// toes, which are bent up by `toes`.
pub(crate) fn sole(toes: f32) -> [Vec2; 3] {
    let ball = Vec2::new(BALL, -ANKLE);
    [
        Vec2::new(HEEL, -ANKLE),
        ball,
        ball + 0.065 * Vec2::from_angle(toes),
    ]
}

/// How far the toes are still bent after they have pushed off, at a share `u` of the way through the air.
pub(crate) fn unbent(u: f32) -> f32 {
    let t = (u / 0.65).min(1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Samples of the way of a foot through the air.
const N: usize = 33;

/// Of one cycle: how far the ankle strays from the straight line between the places it leaves and reaches, ahead and up,
/// and the pitch of the foot. Before the first and after the last sample stands one more, for the speed at the ends.
type Air = [Vec3; N + 2];

fn airs() -> &'static [Air; 3] {
    static A: OnceLock<[Air; 3]> = OnceLock::new();
    A.get_or_init(|| std::array::from_fn(air))
}

/// Smooth curve through samples that repeat.
fn around(a: &[f32; 16], phase: f32) -> f32 {
    let x = phase.rem_euclid(1.0) * 16.0;
    let (i, t) = (x as usize, x.fract());
    let p = |k: usize| a[(i + 15 + k) % 16];
    cubic([p(0), p(1), p(2), p(3)], t)
}

fn cubic([a, b, c, d]: [f32; 4], t: f32) -> f32 {
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

fn air(k: usize) -> Air {
    let g = gait(SPEEDS[k], 0.0);
    let a = &ANGLES[k];
    let time = 1.0 - g.duty;
    // The ankle as the angles have it, in a world where the ground stands still.
    let raw = |u: f32| {
        let phase = g.duty + u * time;
        let [thigh, knee, ankle] =
            [&a.thigh, &a.knee, &a.ankle].map(|c| around(c, phase).to_radians());
        let shin = thigh - knee;
        let hips = g.trunk(phase).hips.y;
        Vec3::new(
            THIGH * thigh.sin() + SHIN * shin.sin() + g.stride * time * u,
            hips - THIGH * thigh.cos() - SHIN * shin.cos(),
            shin + ankle,
        )
    };
    // The same on the ground, just before it leaves and just after it lands.
    let ground = |u: f32, x: f32| {
        let pitch = g.stand_pitch(u);
        (tipped(pitch) + Vec2::new(x, 0.0)).extend(pitch)
    };
    let last = g.landing() - g.stride * g.duty;
    let next = g.landing() + g.stride * time;
    let e = 1e-3;
    let stand = e * g.duty / time;
    let (p0, p1) = (ground(1.0, last), ground(0.0, next));
    let v0 = (p0 - ground(1.0 - e, last)) / stand;
    let v1 = (ground(e, next) - p1) / stand;
    let (q0, q1) = (raw(0.0), raw(1.0));
    let (w0, w1) = ((raw(e) - q0) / e, (q1 - raw(1.0 - e)) / e);
    let sample = |i: usize| {
        let u = i as f32 / (N - 1) as f32;
        let (u2, u3) = (u * u, u * u * u);
        // Bent to leave and land where the ground has it, and as fast.
        let bent = raw(u)
            + (p0 - q0) * (2.0 * u3 - 3.0 * u2 + 1.0)
            + (v0 - w0) * (u3 - 2.0 * u2 + u)
            + (p1 - q1) * (3.0 * u2 - 2.0 * u3)
            + (v1 - w1) * (u3 - u2);
        let line = p0 + (p1 - p0) * u;
        (bent, line)
    };
    // Bent like this the toes would drag, so the foot goes higher, most at the moment where that takes the least.
    let hill = |u: f32, top: f32| (PI * u.powf(0.5f32.ln() / top.ln())).sin().powi(2);
    let lack: Vec<(f32, f32)> = (3..N - 4)
        .map(|i| {
            let u = i as f32 / (N - 1) as f32;
            let foot = sample(i).0;
            let low = sole(-g.stand_pitch(1.0) * unbent(u))
                .map(|p| foot.y + Vec2::from_angle(foot.z).rotate(p).y)
                .into_iter()
                .fold(f32::MAX, f32::min);
            (u, 0.05 * u * (1.0 - u) - low)
        })
        .collect();
    let (higher, top) = (6..=15)
        .map(|k| {
            let top = k as f32 * 0.05;
            let of = |l: &(f32, f32)| l.1 / hill(l.0, top).max(0.25);
            (lack.iter().map(of).fold(0.0, f32::max), top)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap();
    // A runner's foot rises at once, or the leg behind would hold the hips back: `State::raise` sees to that.
    let higher = if k == 0 { higher } else { 0.0 };
    let sample = |i: usize| {
        let (bent, line) = sample(i);
        let up = higher * hill(i as f32 / (N - 1) as f32, top);
        Vec3::new(bent.x - line.x, bent.y - line.y + up, bent.z)
    };
    // How the strays change at the ends, over two samples.
    let way = p1 - p0;
    let ends = [v0, v1].map(|v| (v - Vec3::new(way.x, way.y, 0.0)) * (2.0 / (N - 1) as f32));
    std::array::from_fn(|i| match i {
        0 => sample(1) - ends[0],
        i if i == N + 1 => sample(N - 2) + ends[1],
        i => sample(i - 1),
    })
}

/// A foot in the air at a share `u` of its way: strays ahead and up from the straight line, and its pitch.
pub(crate) fn flight(v: f32, g: &Gait, u: f32) -> Vec3 {
    let read = |a: &Air| {
        let x = u.clamp(0.0, 1.0) * (N - 1) as f32;
        let i = (x as usize).min(N - 2);
        let (a, b, c, d) = (a[i], a[i + 1], a[i + 2], a[i + 3]);
        let t = x - i as f32;
        Vec3::from_array([0, 1, 2].map(|n| cubic([a[n], b[n], c[n], d[n]], t)))
    };
    let (k, t) = between(v);
    let airs = airs();
    if k > 0 {
        return read(&airs[k - 1]).lerp(read(&airs[k]), t);
    }
    // A slow walk is a small one.
    let walk = gait(SPEEDS[0], 0.0);
    let a = read(&airs[0]);
    Vec3::new(a.x * g.stride / walk.stride, a.y * t, a.z * t)
}
