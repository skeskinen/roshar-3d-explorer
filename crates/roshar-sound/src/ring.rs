//! Sounds that go round: a stretch of samples whose end runs into its beginning.
//!
//! Filters go over it twice and keep the second round, when they have forgotten that there was a beginning. What
//! changes slowly has a whole number of turns. So a loop has no seam at all.

use std::f32::consts::TAU;

use crate::RATE;

/// A small generator (xorshift*), so that every start of the program sounds the same.
#[derive(Clone, Debug)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// `0..1`
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }

    /// Between `a` and `b`, in even steps for the ear.
    pub fn pitch(&mut self, a: f32, b: f32) -> f32 {
        a * (b / a).powf(self.unit())
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Pass {
    Low,
    High,
    Band,
}

/// A filter of two poles whose frequency may move (Simper's trapezoidal state variable filter).
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter {
    a: f32,
    b: f32,
}

impl Filter {
    pub fn go(&mut self, pass: Pass, hz: f32, q: f32, x: f32) -> f32 {
        let g = (std::f32::consts::PI * (hz / RATE as f32).min(0.45)).tan();
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let v3 = x - self.b;
        let v1 = a1 * (self.a + g * v3);
        let v2 = self.b + g * v1;
        self.a = 2.0 * v1 - self.a;
        self.b = 2.0 * v2 - self.b;
        match pass {
            Pass::Low => v2,
            Pass::High => x - k * v1 - v2,
            Pass::Band => k * v1,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Ring(pub Vec<f32>);

impl Ring {
    pub fn silent(seconds: f32) -> Self {
        Self(vec![0.0; (seconds * RATE as f32) as usize])
    }

    pub fn noise(seconds: f32, dice: &mut Dice) -> Self {
        let mut r = Self::silent(seconds);
        r.0.iter_mut().for_each(|x| *x = dice.range(-1.0, 1.0));
        r
    }

    /// Something that wanders between 0 and 1, with parts up to `turns` turns a loop.
    pub fn wandering(seconds: f32, turns: usize, dice: &mut Dice) -> Self {
        let mut r = Self::silent(seconds);
        let parts: Vec<(f32, f32, f32)> = (1..=turns)
            .map(|k| {
                let size = (k as f32).powf(-0.5) * dice.range(0.4, 1.0);
                (k as f32, size, dice.range(0.0, TAU))
            })
            .collect();
        // Worked out at some points only, with straight lines between them.
        let points = (r.0.len() / 64).max(turns * 24);
        let at: Vec<f32> = (0..=points)
            .map(|i| {
                let t = i as f32 / points as f32 * TAU;
                parts.iter().map(|(k, a, p)| a * (k * t + p).sin()).sum()
            })
            .collect();
        let step = points as f32 / r.0.len() as f32;
        for (i, x) in r.0.iter_mut().enumerate() {
            let u = i as f32 * step;
            let k = (u as usize).min(points - 1);
            *x = at[k] + (at[k + 1] - at[k]) * (u - k as f32);
        }
        let (lo, hi) = (r.0.iter()).fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(*x), h.max(*x)));
        let scale = 1.0 / (hi - lo).max(1e-6);
        r.0.iter_mut().for_each(|x| *x = (*x - lo) * scale);
        r
    }

    pub fn filter(mut self, pass: Pass, q: f32, hz: impl Fn(usize) -> f32) -> Self {
        let mut f = Filter::default();
        for i in 0..self.0.len() {
            f.go(pass, hz(i), q, self.0[i]);
        }
        for (i, x) in self.0.iter_mut().enumerate() {
            *x = f.go(pass, hz(i), q, *x);
        }
        self
    }

    pub fn low(self, hz: f32) -> Self {
        self.filter(Pass::Low, 0.7, |_| hz)
    }

    pub fn high(self, hz: f32) -> Self {
        self.filter(Pass::High, 0.7, |_| hz)
    }

    pub fn band(self, hz: f32, q: f32) -> Self {
        self.filter(Pass::Band, q, |_| hz)
    }

    /// As loud as another ring says at each moment.
    pub fn shaped(mut self, by: impl Fn(usize) -> f32) -> Self {
        for (i, x) in self.0.iter_mut().enumerate() {
            *x *= by(i);
        }
        self
    }

    pub fn plus(mut self, other: &Self, gain: f32) -> Self {
        for (x, y) in self.0.iter_mut().zip(&other.0) {
            *x += y * gain;
        }
        self
    }

    /// Add something short that begins at sample `at`; what goes over the end comes in at the beginning.
    pub fn put(&mut self, at: usize, sound: impl Iterator<Item = f32>) {
        let n = self.0.len();
        for (i, x) in sound.enumerate() {
            self.0[(at + i) % n] += x;
        }
    }

    pub fn loudness(&self) -> f32 {
        (self.0.iter().map(|x| x * x).sum::<f32>() / self.0.len() as f32).sqrt()
    }
}
