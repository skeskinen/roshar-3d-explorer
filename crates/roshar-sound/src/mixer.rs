//! Mixes voices and shots into samples.

use crate::{Level, Levels, RATE, Shot, Sort, Stereo, VARIANTS, Voice, shot, voice};

/// Seconds in which a voice comes to a new level.
const EASE: f32 = 0.35;
/// More at once are not told apart.
const MOST_SHOTS: usize = 24;

/// The simplest filter against high tones: what distance does to a sound.
#[derive(Clone, Copy, Debug, Default)]
struct Dull(f32);

impl Dull {
    fn go(&mut self, share: f32, x: f32) -> f32 {
        self.0 += (x - self.0) * share;
        self.0
    }
}

struct Playing {
    sound: usize,
    at: f64,
    speed: f64,
    gains: [f32; 2],
    share: f32,
    dull: Dull,
}

pub struct Mixer {
    /// Samples a second of what comes out.
    rate: u32,
    voices: Vec<Stereo>,
    shots: Vec<Vec<f32>>,
    at: [f64; Voice::COUNT],
    now: Levels,
    goal: Levels,
    dull: [[Dull; 2]; Voice::COUNT],
    playing: Vec<Playing>,
    /// Of everything together, and where it is going.
    volume: f32,
    pub loud: f32,
}

/// Equally loud wherever it comes from.
pub fn sides(level: &Level) -> [f32; 2] {
    let angle = (level.pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    let more = level.gain * std::f32::consts::SQRT_2;
    [angle.cos() * more, angle.sin() * more]
}

impl Mixer {
    /// Makes all sounds, which takes a moment.
    pub fn new(rate: u32) -> Self {
        let voices = Voice::ALL.map(|v| std::thread::spawn(move || voice(v)));
        let shots = (Sort::ALL.iter()).flat_map(|s| (0..VARIANTS).map(|form| shot(*s, form)));
        let shots = shots.collect();
        Self {
            rate,
            voices: voices.map(|v| v.join().unwrap()).into(),
            shots,
            at: std::array::from_fn(|k| k as f64 * 31_000.0),
            now: Levels::default(),
            goal: Levels::default(),
            dull: Default::default(),
            playing: Vec::new(),
            volume: 0.0,
            loud: 1.0,
        }
    }

    pub fn set(&mut self, levels: Levels) {
        self.goal = levels;
    }

    pub fn play(&mut self, s: &Shot) {
        if self.playing.len() >= MOST_SHOTS {
            self.playing.remove(0);
        }
        self.playing.push(Playing {
            sound: s.sort as usize * VARIANTS as usize + (s.form % VARIANTS) as usize,
            at: 0.0,
            speed: (s.speed * RATE as f32 / self.rate as f32) as f64,
            gains: sides(&s.level),
            share: self.share(s.level.cutoff),
            dull: Dull::default(),
        });
    }

    fn share(&self, cutoff: f32) -> f32 {
        1.0 - (-std::f32::consts::TAU * cutoff / self.rate as f32).exp()
    }

    /// The next samples: left, right, left and so on.
    pub fn fill(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let frames = out.len() / 2;
        // Levels go to their new values in short straight pieces.
        for piece in out.chunks_mut(2 * 256) {
            self.piece(piece);
        }
        debug_assert!(frames * 2 == out.len());
    }

    fn piece(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        let near = 1.0 - (-(frames as f32) / (EASE * self.rate as f32)).exp();
        let step = RATE as f64 / self.rate as f64;
        for k in 0..Voice::COUNT {
            let (goal, now) = (self.goal.0[k], &mut self.now.0[k]);
            let from = sides(now);
            now.gain += (goal.gain - now.gain) * near;
            now.pan += (goal.pan - now.pan) * near;
            now.cutoff += (goal.cutoff - now.cutoff) * near;
            let to = sides(now);
            let sound = &self.voices[k];
            let n = sound[0].len() as f64;
            if now.gain < 1e-4 && goal.gain < 1e-4 {
                self.at[k] = (self.at[k] + step * frames as f64) % n;
                continue;
            }
            let share = 1.0 - (-std::f32::consts::TAU * now.cutoff / self.rate as f32).exp();
            for (i, frame) in out.chunks_exact_mut(2).enumerate() {
                let at = self.at[k];
                let u = i as f32 / frames as f32;
                for side in 0..2 {
                    let x = self.dull[k][side].go(share, between(&sound[side], at, true));
                    frame[side] += x * (from[side] + (to[side] - from[side]) * u);
                }
                self.at[k] = (at + step) % n;
            }
        }
        for p in &mut self.playing {
            let sound = &self.shots[p.sound];
            for frame in out.chunks_exact_mut(2) {
                if p.at >= sound.len() as f64 {
                    break;
                }
                let x = p.dull.go(p.share, between(sound, p.at, false));
                frame[0] += x * p.gains[0];
                frame[1] += x * p.gains[1];
                p.at += p.speed;
            }
        }
        let shots = &self.shots;
        (self.playing).retain(|p| p.at < shots[p.sound].len() as f64);
        let from = self.volume;
        self.volume += (self.loud - from) * near;
        for (i, frame) in out.chunks_exact_mut(2).enumerate() {
            let volume = from + (self.volume - from) * (i as f32 / frames as f32);
            for x in frame {
                // Never beyond 1, however much comes together.
                *x = (*x * volume).tanh();
            }
        }
    }
}

/// A sound between two of its samples.
fn between(sound: &[f32], at: f64, round: bool) -> f32 {
    let i = at as usize;
    let t = (at - i as f64) as f32;
    let a = sound[i];
    let b = match sound.get(i + 1) {
        Some(b) => *b,
        None if round => sound[0],
        None => 0.0,
    };
    a + (b - a) * t
}

/// Samples of two sides as a file of 16 bits.
pub fn wav(rate: u32, samples: &[f32]) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * 4).to_le_bytes());
    out.extend(4u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend((samples.iter()).flat_map(|x| ((x * 32_767.0) as i16).to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_without_clicks_and_never_too_loud() {
        let mut m = Mixer::new(48_000);
        let mut out = vec![0.0; 48_000 * 2];
        m.fill(&mut out);
        assert!(out.iter().all(|x| *x == 0.0), "silence at first");
        // Wind to the left only.
        let mut levels = Levels::default();
        levels[Voice::Wind] = Level {
            gain: 1.0,
            pan: -1.0,
            ..Level::default()
        };
        m.set(levels);
        m.fill(&mut out);
        m.fill(&mut out);
        let power = |side: usize| out.iter().skip(side).step_by(2).map(|x| x * x).sum::<f32>();
        assert!(power(0) > 100.0 * power(1), "{} {}", power(0), power(1));
        // Everything at once.
        m.set(Levels(
            [Level {
                gain: 1.5,
                ..Level::default()
            }; Voice::COUNT],
        ));
        for form in 0..40 {
            m.play(&Shot {
                sort: Sort::Crack,
                form,
                level: Level {
                    gain: 1.0,
                    ..Level::default()
                },
                speed: 1.0,
            });
        }
        let start = std::time::Instant::now();
        for _ in 0..3 {
            m.fill(&mut out);
        }
        println!("a second of all takes {:?}", start.elapsed() / 3);
        assert!(out.iter().all(|x| x.abs() <= 1.0));
        assert!(m.playing.len() <= MOST_SHOTS);
        // And off.
        m.loud = 0.0;
        for _ in 0..4 {
            m.fill(&mut out);
        }
        assert!(out.iter().all(|x| x.abs() < 1e-3));
    }

    #[test]
    fn a_file_has_a_header_and_all_samples() {
        let file = wav(48_000, &[0.0, 1.0, -1.0, 0.5]);
        assert_eq!(file.len(), 44 + 8);
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(file[46..48], 32_767i16.to_le_bytes());
    }
}
