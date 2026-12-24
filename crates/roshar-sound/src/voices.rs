//! The voices that go on.

use std::f32::consts::TAU;

use crate::{
    RATE, Stereo, Voice,
    ring::{Dice, Filter, Pass, Ring},
};

/// Every voice comes round after this many seconds.
const SECONDS: f32 = 12.0;
/// All are made equally loud, as the root of the mean square.
const LOUD: f32 = 0.10;

/// One turn of a voice, from its end straight into its beginning.
pub fn voice(v: Voice) -> Stereo {
    let make = match v {
        Voice::Wind => wind,
        Voice::Howl => howl,
        Voice::Storm => storm,
        Voice::Rain => rain,
        Voice::Surf => surf,
        Voice::Stream => stream,
        Voice::Falls => falls,
        Voice::Leaves => leaves,
        Voice::Crowd => crowd,
        Voice::Fire => fire,
        Voice::Beads => beads,
        Voice::Hum => hum,
    };
    [0u64, 1].map(|side| {
        let mut dice = Dice::new(1_000 * (v as u64 + 1) + side);
        let ring = make(&mut dice).high(24.0);
        let scale = LOUD / ring.loudness().max(1e-9);
        ring.0.into_iter().map(|x| soft(x * scale)).collect()
    })
}

/// Leaves quiet sounds as they are and rounds off peaks.
fn soft(x: f32) -> f32 {
    0.8 * (x / 0.8).tanh()
}

fn noise(dice: &mut Dice) -> Ring {
    Ring::noise(SECONDS, dice)
}

fn wandering(turns: usize, dice: &mut Dice) -> Ring {
    Ring::wandering(SECONDS, turns, dice)
}

/// Gusts open the filter as they grow louder.
fn wind(dice: &mut Dice) -> Ring {
    let gusts = wandering(9, dice);
    let low = noise(dice)
        .filter(Pass::Low, 0.6, |i| 160.0 + 420.0 * gusts.0[i].powi(2))
        .shaped(|i| 0.35 + 0.65 * gusts.0[i]);
    let air = noise(dice)
        .filter(Pass::Band, 0.7, |i| 500.0 + 900.0 * gusts.0[i])
        .shaped(|i| gusts.0[i].powi(3));
    low.plus(&air, 0.24)
}

/// Air drawn through narrow places: soft tones that slide.
fn howl(dice: &mut Dice) -> Ring {
    let mut all = Ring::silent(SECONDS);
    for (hz, gain) in [(210.0, 1.0), (330.0, 0.7), (520.0, 0.45), (790.0, 0.2)] {
        let slide = wandering(6, dice);
        let swell = wandering(5, dice);
        let tone = noise(dice)
            .filter(Pass::Band, 14.0, |i| hz * (0.82 + 0.4 * slide.0[i]))
            .filter(Pass::Band, 9.0, |i| hz * (0.82 + 0.4 * slide.0[i]))
            .shaped(|i| swell.0[i].powi(2));
        all = all.plus(&tone, gain);
    }
    all
}

/// A wall of air: deep, uneven, with tearing gusts on top.
fn storm(dice: &mut Dice) -> Ring {
    let (heave, tear) = (wandering(14, dice), wandering(40, dice));
    let deep = noise(dice)
        .low(110.0)
        .low(160.0)
        .shaped(|i| 0.5 + 0.5 * heave.0[i]);
    let roar = noise(dice)
        .filter(Pass::Low, 0.8, |i| 240.0 + 700.0 * tear.0[i].powi(2))
        .shaped(|i| 0.25 + 0.75 * tear.0[i] * heave.0[i]);
    let hiss = noise(dice)
        .band(2_600.0, 0.6)
        .shaped(|i| tear.0[i].powi(3) * heave.0[i]);
    deep.plus(&roar, 0.55).plus(&hiss, 0.05)
}

/// Sheets of rain, and drops close by.
fn rain(dice: &mut Dice) -> Ring {
    let sheets = wandering(20, dice);
    let far = noise(dice)
        .high(1_300.0)
        .low(6_500.0)
        .shaped(|i| 0.7 + 0.3 * sheets.0[i]);
    let mut near = Ring::silent(SECONDS);
    for _ in 0..(260.0 * SECONDS) as usize {
        let at = (dice.unit() * near.0.len() as f32) as usize;
        let (hz, size) = (dice.pitch(900.0, 5_200.0), dice.unit().powi(4) + 0.03);
        near.put(at, ping(hz, 0.004, size));
    }
    far.plus(&near, 1.1)
}

/// A sine that dies away within some times `seconds`.
fn ping(hz: f32, seconds: f32, gain: f32) -> impl Iterator<Item = f32> {
    let rate = RATE as f32;
    (0..(seconds * 7.0 * rate) as usize).map(move |i| {
        let t = i as f32 / rate;
        gain * (TAU * hz * t).sin() * (-t / seconds).exp() * (t * 4_000.0).min(1.0)
    })
}

/// Three waves, each of which rises, breaks and runs out over the stones.
fn surf(dice: &mut Dice) -> Ring {
    let n = (SECONDS * RATE as f32) as usize;
    let mut swell = vec![0.0f32; n];
    let mut crash = vec![0.0f32; n];
    let mut draw = vec![0.0f32; n];
    for k in 0..3 {
        let start = (k as f32 + dice.range(-0.12, 0.12)) / 3.0;
        let size = dice.range(0.7, 1.0);
        for i in 0..n {
            // Seconds since this wave began to rise.
            let t = (i as f32 / n as f32 - start).rem_euclid(1.0) * SECONDS;
            let rise = (t / 2.2).min(1.0).powi(3);
            swell[i] += size * rise * (-(t - 2.2).max(0.0) / 1.0).exp();
            let broken = ((t - 1.9) / 0.35).clamp(0.0, 1.0);
            crash[i] += size * broken * (-(t - 2.25).max(0.0) / 0.8).exp();
            let out = ((t - 2.6) / 0.9).clamp(0.0, 1.0);
            draw[i] += size * out * (-(t - 3.5).max(0.0) / 1.3).exp();
        }
    }
    let deep = noise(dice).low(260.0).shaped(|i| 0.10 + swell[i]);
    let foam = noise(dice)
        .filter(Pass::Low, 0.6, |i| 700.0 + 2_600.0 * crash[i].min(1.0))
        .high(180.0)
        .shaped(|i| 0.05 + crash[i]);
    let stones = noise(dice).band(3_400.0, 0.7).shaped(|i| 0.04 + draw[i]);
    deep.plus(&foam, 0.75).plus(&stones, 0.22)
}

/// Bubbles, which ring higher as they come up, over a soft rush.
fn stream(dice: &mut Dice) -> Ring {
    let rush = noise(dice).band(700.0, 0.5);
    let mut bubbles = Ring::silent(SECONDS);
    for _ in 0..(95.0 * SECONDS) as usize {
        let at = (dice.unit() * bubbles.0.len() as f32) as usize;
        let hz = dice.pitch(260.0, 1_900.0);
        let (long, size) = (dice.range(0.012, 0.045), dice.unit().powi(3));
        let (bend, gain) = (dice.range(2.0, 9.0), size * (500.0 / hz).sqrt());
        let mut turn = 0.0f32;
        bubbles.put(
            at,
            (0..(long * 6.0 * RATE as f32) as usize).map(move |i| {
                let t = i as f32 / RATE as f32;
                turn += hz * (1.0 + bend * t) / RATE as f32;
                gain * (TAU * turn).sin() * (-t / long).exp() * (t * 900.0).min(1.0)
            }),
        );
    }
    bubbles.plus(&rush, 0.10)
}

fn falls(dice: &mut Dice) -> Ring {
    let pulse = wandering(60, dice);
    let deep = noise(dice).low(320.0).shaped(|i| 0.75 + 0.25 * pulse.0[i]);
    let spray = noise(dice).band(1_500.0, 0.35);
    deep.plus(&spray, 0.32)
}

/// Gusts go through one crown after the other.
fn leaves(dice: &mut Dice) -> Ring {
    let mut all = Ring::silent(SECONDS);
    for hz in [2_100.0, 3_300.0, 4_900.0] {
        let gust = wandering(9, dice);
        let flutter = wandering(130, dice);
        let one = noise(dice)
            .band(hz, 0.9)
            .shaped(|i| gust.0[i].powi(3) * (0.3 + 0.7 * flutter.0[i]));
        all = all.plus(&one, 1.0);
    }
    all
}

/// People talking, each on their own pitch, in syllables with the tones of vowels but without words.
fn crowd(dice: &mut Dice) -> Ring {
    const PEOPLE: usize = 26;
    /// The two lowest tones of some vowels.
    const VOWELS: [(f32, f32); 6] = [
        (730.0, 1_150.0),
        (560.0, 1_780.0),
        (320.0, 2_200.0),
        (520.0, 900.0),
        (350.0, 800.0),
        (480.0, 1_400.0),
    ];
    let rate = RATE as f32;
    let mut all = Ring::silent(SECONDS);
    let n = all.0.len();
    for _ in 0..PEOPLE {
        let low = dice.unit() < 0.5;
        let voice = if low {
            dice.range(92.0, 135.0)
        } else {
            dice.range(165.0, 235.0)
        };
        let throat = if low { 1.0 } else { 1.16 };
        let near = 0.15 + 0.85 * dice.unit().powi(3);
        let pace = dice.range(4.0, 5.6);
        let mut at = dice.unit() * SECONDS;
        let end = at + SECONDS - 0.4;
        while at < end {
            // Some words, then listening.
            let words = 4 + (dice.unit() * 14.0) as usize;
            let lift = dice.range(0.95, 1.25);
            for k in 0..words {
                let long = dice.range(0.75, 1.3) / pace;
                let (f1, f2) = VOWELS[(dice.unit() * 5.999) as usize];
                // The melody falls towards the end.
                let share = k as f32 / words as f32;
                let hz = voice * (lift + (0.88 - lift) * share) * dice.range(0.95, 1.05);
                let loud = near * dice.range(0.5, 1.0);
                let mut parts = [Filter::default(); 3];
                let mut turn = 0.0f32;
                let hush = dice.unit() < 0.35;
                let mut own = Dice::new((at * 1e4) as u64 + 77);
                let count = (long * rate) as usize;
                let tone = (0..count).map(move |i| {
                    let t = i as f32 / count as f32;
                    turn = (turn + hz * (1.0 - 0.04 * t) / rate).fract();
                    // Air through the glottis: a saw without its sharpest edge.
                    let saw = 1.0 - 2.0 * turn;
                    let shape = (t / 0.16).min(1.0) * ((1.0 - t) / 0.35).min(1.0);
                    let vowel = parts[0].go(Pass::Band, f1 * throat, 7.0, saw)
                        + 0.55 * parts[1].go(Pass::Band, f2 * throat, 9.0, saw);
                    let s = if hush && t < 0.22 {
                        let breath = own.range(-1.0, 1.0);
                        0.12 * parts[2].go(Pass::Band, 3_600.0, 1.2, breath) * (1.0 - t / 0.22)
                    } else {
                        0.0
                    };
                    loud * (vowel * shape + s)
                });
                all.put((at * rate) as usize % n, tone);
                at += long;
            }
            at += dice.range(0.3, 2.4);
        }
    }
    // Walls and distance take the edge off, and feet and wares fill the gaps.
    let bustle = wandering(30, dice);
    let feet = noise(dice)
        .band(420.0, 0.6)
        .shaped(|i| 0.4 + 0.6 * bustle.0[i]);
    let echo = all.clone();
    let mut room = Ring::silent(SECONDS);
    for (late, gain) in [(0.031, 0.35), (0.053, 0.28), (0.089, 0.2), (0.137, 0.13)] {
        room.put((late * rate) as usize, echo.0.iter().map(|x| x * gain));
    }
    let scale = all.loudness();
    all.plus(&room, 1.0).low(3_000.0).plus(&feet, 0.6 * scale)
}

/// A low flutter, and wood that cracks.
fn fire(dice: &mut Dice) -> Ring {
    let flutter = wandering(110, dice);
    let burn = noise(dice).low(420.0).shaped(|i| 0.3 + 0.7 * flutter.0[i]);
    let mut cracks = Ring::silent(SECONDS);
    for _ in 0..(16.0 * SECONDS) as usize {
        let at = (dice.unit() * cracks.0.len() as f32) as usize;
        let size = dice.unit().powi(4) * 2.0 + 0.05;
        let mut own = dice.clone();
        let mut f = Filter::default();
        let hz = dice.pitch(900.0, 4_000.0);
        let long = dice.range(0.002, 0.009);
        let sound = (0..(long * 6.0 * RATE as f32) as usize).map(move |i| {
            let t = i as f32 / RATE as f32;
            size * f.go(Pass::Band, hz, 1.5, own.range(-1.0, 1.0)) * (-t / long).exp()
        });
        cracks.put(at, sound);
    }
    let scale = burn.loudness() / cracks.loudness();
    burn.plus(&cracks, 0.7 * scale)
}

/// Uncountable glass beads that roll over each other in slow waves.
fn beads(dice: &mut Dice) -> Ring {
    let waves = wandering(5, dice);
    let mut all = Ring::silent(SECONDS);
    let n = all.0.len();
    for _ in 0..(520.0 * SECONDS) as usize {
        let at = (dice.unit() * n as f32) as usize;
        if dice.unit() > 0.12 + waves.0[at].powi(2) {
            continue;
        }
        let hz = dice.pitch(1_700.0, 7_500.0);
        let size = dice.unit().powi(4) + 0.02;
        let long = dice.range(0.004, 0.016);
        all.put(at, ping(hz, long, size));
        // Glass does not ring in whole multiples.
        all.put(at, ping(hz * 1.73, long * 0.6, size * 0.5));
    }
    let roll = noise(dice)
        .band(1_100.0, 0.6)
        .shaped(|i| waves.0[i].powi(2));
    let scale = all.loudness() / roll.loudness();
    all.plus(&roll, 0.14 * scale)
}

/// A few low tones in fifths and octaves that come and go.
fn hum(dice: &mut Dice) -> Ring {
    let mut all = Ring::silent(SECONDS);
    let n = all.0.len() as f32;
    for (turns, gain) in [
        (990.0, 1.0),
        (1_484.0, 0.7),
        (1_980.0, 0.5),
        (2_967.0, 0.25),
        (3_960.0, 0.1),
    ] {
        let swell = wandering(3, dice);
        // Whole turns a loop, so that it closes.
        let detune = [0.0f32, 1.0, -2.0].map(|d| turns + d);
        let phase = dice.range(0.0, TAU);
        for (i, x) in all.0.iter_mut().enumerate() {
            let t = i as f32 / n;
            let tone: f32 = (detune.iter())
                .map(|k| (TAU * (k * t).fract() + phase).sin())
                .sum();
            *x += gain * tone * (0.25 + 0.75 * swell.0[i]);
        }
    }
    let air = noise(dice).band(240.0, 0.8);
    let scale = all.loudness() / air.loudness();
    all.plus(&air, 0.25 * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voices_are_loud_clean_and_have_no_seam() {
        for v in Voice::ALL {
            let start = std::time::Instant::now();
            let [left, right] = voice(v);
            let took = start.elapsed();
            assert_ne!(left[..1_000], right[..1_000], "{v:?} is flat");
            for x in [&left, &right] {
                let ring = Ring(x.clone());
                let peak = x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                let step = |i: usize| (x[(i + 1) % x.len()] - x[i]).abs();
                let usual = (0..x.len() - 1).map(step).fold(0.0, f32::max);
                let seam = step(x.len() - 1);
                let even = x.iter().sum::<f32>() / x.len() as f32;
                println!(
                    "{v:?}: loudness {:.3}, peak {peak:.2}, seam {seam:.4} of at most {usual:.4}, {took:?}",
                    ring.loudness()
                );
                assert!((0.07..0.11).contains(&ring.loudness()), "{v:?}");
                assert!(peak <= 0.8 && even.abs() < 1e-3, "{v:?}: {peak} {even}");
                assert!(seam <= usual, "{v:?}: {seam}");
            }
        }
    }
}
