//! Sounds that are heard once.

use std::f32::consts::TAU;

use crate::{
    Level, RATE,
    ring::{Dice, Filter, Pass},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sort {
    /// Steps on different ground.
    Stone,
    Earth,
    Grass,
    Snow,
    Wood,
    Water,
    Glass,
    /// Of something as heavy as a house.
    Giant,
    /// Of a flyer.
    Cry,
    /// Shaft on shaft.
    Clash,
    /// Thunder nearby and far away.
    Crack,
    Thunder,
}

impl Sort {
    pub const COUNT: usize = 12;
    pub const ALL: [Sort; Self::COUNT] = [
        Sort::Stone,
        Sort::Earth,
        Sort::Grass,
        Sort::Snow,
        Sort::Wood,
        Sort::Water,
        Sort::Glass,
        Sort::Giant,
        Sort::Cry,
        Sort::Clash,
        Sort::Crack,
        Sort::Thunder,
    ];
}

/// Every sort comes in this many forms, so that no two steps are the same.
pub const VARIANTS: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub sort: Sort,
    /// Which form, below `VARIANTS`.
    pub form: u32,
    pub level: Level,
    /// How fast it is played, 1 as it was made.
    pub speed: f32,
}

type Sound = Vec<f32>;

/// The samples of a shot, for both ears.
pub fn shot(sort: Sort, form: u32) -> Sound {
    let mut dice = Dice::new(50_000 + 100 * sort as u64 + form as u64);
    let d = &mut dice;
    let (mut s, loud) = match sort {
        Sort::Stone => (
            // The heel, then the ball.
            step(d, |d, s, at, size| {
                knock(d, s, at, size * 1.4, 1_700.0, 0.011);
                thump(s, at, size * 0.55, d.range(120.0, 150.0), 0.020);
                grains(d, s, at, 0.05, 14, size * 0.25, (2_500.0, 6_000.0));
            }),
            0.5,
        ),
        Sort::Earth => (
            step(d, |d, s, at, size| {
                knock(d, s, at, size * 1.1, 560.0, 0.022);
                thump(s, at, size * 0.55, d.range(90.0, 110.0), 0.028);
                grains(d, s, at, 0.09, 40, size * 0.22, (900.0, 3_200.0));
            }),
            0.45,
        ),
        Sort::Grass => (
            step(d, |d, s, at, size| {
                knock(d, s, at, size * 0.25, 420.0, 0.025);
                thump(s, at, size * 0.5, d.range(65.0, 80.0), 0.030);
                hush(d, s, at, 0.15, size * 0.5, 3_400.0);
            }),
            0.32,
        ),
        Sort::Snow => (
            step(d, |d, s, at, size| {
                thump(s, at, size * 0.4, 75.0, 0.030);
                grains(d, s, at, 0.16, 190, size * 0.3, (700.0, 2_600.0));
            }),
            0.40,
        ),
        Sort::Wood => (
            step(d, |d, s, at, size| {
                let hz = d.range(150.0, 200.0);
                for (k, (times, gain)) in [(1.0, 1.0), (1.92, 0.5), (2.9, 0.3), (4.3, 0.15)]
                    .into_iter()
                    .enumerate()
                {
                    let long = 0.055 / (1.0 + 0.5 * k as f32);
                    thump(s, at, size * gain, hz * times, long);
                }
                knock(d, s, at, size * 0.5, 1_100.0, 0.008);
            }),
            0.5,
        ),
        Sort::Water => {
            let mut s = silence(0.7);
            hush(d, &mut s, 0.0, 0.35, 0.8, 1_300.0);
            hush(d, &mut s, 0.12, 0.45, 0.4, 2_600.0);
            for _ in 0..16 {
                let at = d.range(0.04, 0.5);
                let (hz, size) = (d.pitch(350.0, 1_500.0), d.range(0.05, 0.35));
                rising(&mut s, at, size, hz, d.range(0.012, 0.035));
            }
            (s, 0.42)
        }
        Sort::Glass => (
            step(d, |d, s, at, size| {
                for _ in 0..9 {
                    let (hz, late) = (d.pitch(1_500.0, 6_500.0), d.range(0.0, 0.10));
                    let gain = size * d.range(0.06, 0.3);
                    let long = d.range(0.008, 0.035);
                    thump(s, at + late, gain, hz, long);
                    thump(s, at + late, gain * 0.5, hz * 1.73, long * 0.6);
                }
                thump(s, at, size * 0.5, 100.0, 0.02);
            }),
            0.40,
        ),
        Sort::Giant => {
            // Three hard toes, one after the other, and then the weight.
            let mut s = silence(1.6);
            for _ in 0..3 {
                let (at, size) = (d.range(0.0, 0.07), d.range(0.3, 0.5));
                knock(d, &mut s, at, size, 850.0, 0.018);
                grains(d, &mut s, at, 0.10, 22, 0.20, (900.0, 3_400.0));
            }
            let hz = d.range(44.0, 54.0);
            thump(&mut s, 0.06, 1.0, hz, 0.11);
            thump(&mut s, 0.07, 0.5, hz * 1.9, 0.06);
            // Pebbles come to rest.
            grains(d, &mut s, 0.25, 0.8, 26, 0.07, (1_500.0, 5_000.0));
            (s, 0.6)
        }
        Sort::Cry => {
            // Hollow, like wind over the mouth of a jar: up quickly, then down, and once more but lower.
            let mut s = silence(1.7);
            let hz = d.range(620.0, 780.0);
            let (second, lower) = (d.range(0.45, 0.62), d.range(0.78, 0.9));
            hoot(d, &mut s, 0.0, 1.0, hz, 0.42);
            hoot(d, &mut s, second, 0.6, hz * lower, 0.65);
            (s, 0.45)
        }
        Sort::Clash => {
            // Hard wood, and now and then the heads ring.
            let mut s = silence(0.7);
            let hz = d.range(330.0, 460.0);
            for (times, gain) in [(1.0, 0.8), (2.76, 0.55), (5.4, 0.25)] {
                thump(&mut s, 0.0, gain, hz * times, 0.030 / times.sqrt());
            }
            knock(d, &mut s, 0.0, 1.1, 1_900.0, 0.006);
            let (late, again) = (d.range(0.05, 0.12), d.range(0.1, 0.5));
            knock(d, &mut s, late, again, 1_300.0, 0.010);
            if form.is_multiple_of(2) {
                let hz = d.range(1_900.0, 2_600.0);
                for (times, gain) in [(1.0, 0.16), (1.53, 0.12), (2.31, 0.07)] {
                    thump(&mut s, 0.0, gain, hz * times, 0.085);
                }
            }
            (s, 0.55)
        }
        Sort::Crack => {
            let mut s = silence(7.0);
            for _ in 0..7 {
                let (at, hz) = (d.range(0.0, 0.16), d.range(1_200.0, 3_500.0));
                knock(d, &mut s, at, 0.5, hz, 0.05);
            }
            rumble(d, &mut s, 0.05, 26, 1.0, 900.0);
            (s, 0.8)
        }
        Sort::Thunder => {
            let mut s = silence(9.0);
            rumble(d, &mut s, 0.0, 22, 0.35, 260.0);
            (s, 0.65)
        }
    };
    // Nothing breaks off.
    let tail = (0.02 * RATE as f32) as usize;
    let n = s.len();
    for (i, x) in s[n - tail..].iter_mut().enumerate() {
        *x *= 1.0 - i as f32 / tail as f32;
    }
    let peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    s.iter_mut().for_each(|x| *x *= loud / peak);
    s
}

fn silence(seconds: f32) -> Sound {
    vec![0.0; (seconds * RATE as f32) as usize]
}

/// Heel and ball of a foot, each made by `part` at a time and with a size.
fn step(dice: &mut Dice, part: impl Fn(&mut Dice, &mut Sound, f32, f32)) -> Sound {
    let mut s = silence(0.45);
    let heel = dice.range(0.8, 1.0);
    part(dice, &mut s, 0.0, heel);
    let (at, ball) = (dice.range(0.075, 0.11), dice.range(0.35, 0.55));
    part(dice, &mut s, at, ball);
    s
}

fn add(s: &mut Sound, at: f32, seconds: f32, mut sound: impl FnMut(f32) -> f32) {
    let rate = RATE as f32;
    let from = (at * rate) as usize;
    let to = (from + (seconds * rate) as usize).min(s.len());
    for (i, x) in s[from.min(to)..to].iter_mut().enumerate() {
        *x += sound(i as f32 / rate);
    }
}

/// A burst of noise around a frequency.
fn knock(dice: &mut Dice, s: &mut Sound, at: f32, size: f32, hz: f32, long: f32) {
    let mut f = Filter::default();
    add(s, at, long * 8.0, |t| {
        size * f.go(Pass::Band, hz, 0.9, dice.range(-1.0, 1.0)) * (-t / long).exp()
    });
}

/// A breathy tone that rises to `hz` and sinks again.
fn hoot(dice: &mut Dice, s: &mut Sound, at: f32, size: f32, hz: f32, long: f32) {
    let mut turn = 0.0f32;
    let mut breath = Filter::default();
    add(s, at, long, |t| {
        let u = t / long;
        let bow = (u * std::f32::consts::PI).sin();
        let now = hz * (0.72 + 0.28 * (u * 2.6).min(1.0) - 0.30 * (u - 0.4).max(0.0));
        turn += TAU * now * (1.0 + 0.012 * (t * 34.0).sin()) / RATE as f32;
        let tone = turn.sin() + 0.28 * (2.0 * turn).sin() + 0.10 * (3.0 * turn).sin();
        let air = breath.go(Pass::Band, now * 1.5, 1.2, dice.range(-1.0, 1.0));
        size * bow.powf(0.7) * (tone + 0.8 * air)
    });
}

/// A tone that falls a little and dies away.
fn thump(s: &mut Sound, at: f32, size: f32, hz: f32, long: f32) {
    let mut turn = 0.0f32;
    add(s, at, long * 7.0, |t| {
        turn += hz * (1.0 + 0.35 * (-t / 0.012).exp()) / RATE as f32;
        size * (TAU * turn).sin() * (-t / long).exp() * (t * 1_500.0).min(1.0)
    });
}

/// A bubble.
fn rising(s: &mut Sound, at: f32, size: f32, hz: f32, long: f32) {
    let mut turn = 0.0f32;
    add(s, at, long * 6.0, |t| {
        turn += hz * (1.0 + 7.0 * t) / RATE as f32;
        size * (TAU * turn).sin() * (-t / long).exp() * (t * 900.0).min(1.0)
    });
}

/// Many little knocks within `long` seconds.
fn grains(
    dice: &mut Dice,
    s: &mut Sound,
    at: f32,
    long: f32,
    count: usize,
    size: f32,
    (lo, hi): (f32, f32),
) {
    for _ in 0..count {
        let late = at + long * dice.unit().powf(1.4);
        let (hz, gain) = (dice.pitch(lo, hi), size * dice.unit());
        let tiny = dice.range(0.001, 0.004);
        knock(dice, s, late, gain, hz, tiny);
    }
}

/// A soft rush that swells and fades.
fn hush(dice: &mut Dice, s: &mut Sound, at: f32, long: f32, size: f32, hz: f32) {
    let mut f = Filter::default();
    add(s, at, long, |t| {
        let u = t / long;
        let shape = (u / 0.2).min(1.0) * (1.0 - u).powi(2);
        size * f.go(Pass::Band, hz * (1.2 - 0.5 * u), 0.7, dice.range(-1.0, 1.0)) * shape
    });
}

/// Claps of thunder from further and further away, each duller than the one before.
fn rumble(dice: &mut Dice, s: &mut Sound, at: f32, count: usize, first: f32, hz: f32) {
    let long = s.len() as f32 / RATE as f32 - at;
    let mut late = 0.0;
    for k in 0..count {
        let share = late / long;
        let size = if k == 0 {
            first
        } else {
            dice.range(0.3, 1.0) * (1.0 - share).powi(2)
        };
        let (rise, fall) = (dice.range(0.02, 0.25), dice.range(0.3, 1.0));
        let dull = hz * (1.0 - 0.75 * share) * dice.range(0.5, 1.0);
        let mut f = [Filter::default(); 2];
        add(s, at + late, rise + fall * 5.0, |t| {
            let x = f[0].go(Pass::Low, dull, 0.7, dice.range(-1.0, 1.0));
            let x = f[1].go(Pass::Low, dull * 1.4, 0.7, x);
            // Low tones need more to be as loud.
            let more = (300.0 / dull).sqrt().max(1.0);
            size * more * x * (t / rise).min(1.0) * (-(t - rise).max(0.0) / fall).exp()
        });
        late += dice.range(0.05, 2.0 * long * 0.55 / count as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shots_begin_and_end_in_silence_and_differ() {
        for sort in Sort::ALL {
            let all: Vec<Sound> = (0..VARIANTS).map(|k| shot(sort, k)).collect();
            for s in &all {
                let peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!((0.3..0.81).contains(&peak), "{sort:?}: {peak}");
                assert!(s.iter().all(|x| x.is_finite()));
                assert!(s.last().unwrap().abs() < 0.002, "{sort:?}");
            }
            assert_ne!(all[0], all[1], "{sort:?}");
        }
    }
}
