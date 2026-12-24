//! The slots of Yeddaw, a city cut down into a plain of fields with Shardblades: one long street that
//! winds out from the round pit of the Grand Indicium, alleys between its turns, squares, and ramps up to
//! the fields. The houses in their walls are in `city::yeddaw`.

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::OnceLock;

use glam::{DVec2, IVec2, Vec2};

use crate::noise::{hash2, smoothstep, splitmix64, u64_to_f32};

pub(crate) const CENTER: DVec2 = DVec2::new(1_765_376.0, 1_044_480.0);
/// The pit in the middle.
pub(crate) const PIT_M: f32 = 150.0;
/// Between two turns of the long street, and how often it goes round.
const PITCH_M: f32 = 150.0;
const TURNS: f32 = 5.6;
/// Fields reach this far from the middle.
pub(crate) const FIELDS_M: f32 = 1_420.0;
/// Of the houses in the walls, from the street to the rock.
pub(crate) const HOUSE_M: f32 = 4.8;
const BUCKET_M: f32 = 48.0;

/// A stretch of a street, or a square where both ends are the same.
#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub a: Vec2,
    pub b: Vec2,
    /// Half the width between the houses.
    pub half: f32,
    /// Share of the full depth at both ends; above 1 is as deep as 1.
    pub deep: [f32; 2],
}

impl Slot {
    /// Distance from the middle of the street, and the share of the depth there.
    fn at(&self, p: Vec2) -> (f32, f32) {
        let d = self.b - self.a;
        let t = ((p - self.a).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0);
        let deep = self.deep[0] + (self.deep[1] - self.deep[0]) * t;
        (p.distance(self.a + d * t), deep.min(1.0))
    }
}

pub(crate) struct Slots {
    /// Courses of the streets, each with half its width; the first is the long street.
    pub streets: Vec<(Vec<Vec2>, f32)>,
    /// Ramps from the fields: the upper end first.
    pub ramps: Vec<[Vec2; 2]>,
    /// Place and radius.
    pub squares: Vec<(Vec2, f32)>,
    all: Vec<Slot>,
    near: HashMap<IVec2, Vec<u16>>,
}

/// Point of the long street after `turns` rounds.
fn spiral(turns: f32) -> Vec2 {
    let a = turns * TAU + 0.6;
    let wave = 11.0 * (a * 3.0 + 1.0).sin() + 7.0 * (a * 7.3).sin();
    let r = PIT_M + 40.0 + PITCH_M * turns + wave * smoothstep(0.0, 0.3, turns);
    Vec2::from_angle(a) * r
}

fn lay_out() -> Slots {
    let mut streets = Vec::new();
    let mut squares = vec![(Vec2::ZERO, PIT_M)];
    let mut ramps = Vec::new();
    // Steps of about 14 m.
    let n = (0..).map(|i| i as f32 * 0.004);
    let mut long = vec![spiral(0.0)];
    for t in n.take_while(|&t| t <= TURNS) {
        if spiral(t).distance(*long.last().unwrap()) > 14.0 {
            long.push(spiral(t));
        }
    }
    let end = *long.last().unwrap();
    streets.push((long, 7.5));

    let mut state = 0x5EDD_A301_u64;
    let mut dice = |lo: f32, hi: f32| {
        state = splitmix64(state);
        lo + (hi - lo) * u64_to_f32(state)
    };
    // Into the pit, and from turn to turn.
    let mut alley = |from: Vec2, to: Vec2, bend: f32, half: f32| {
        let d = to - from;
        let k = (d.length() / 13.0).ceil() as usize;
        let line = (0..=k).map(|i| {
            let t = i as f32 / k as f32;
            from + d * t + d.perp().normalize_or_zero() * (t * TAU * 0.5).sin() * bend
        });
        streets.push((line.collect(), half));
    };
    for i in 0..6 {
        let t = (i as f32 + 0.5) / 6.0;
        let to = spiral(t);
        alley(to.normalize() * (PIT_M - 8.0), to, 0.0, 6.0);
    }
    for ring in 0..5 {
        let count = 7 + 3 * ring;
        for i in 0..count {
            let t = ring as f32 + (i as f32 + dice(0.15, 0.85)) / count as f32;
            let lean = dice(-0.035, 0.035) / (1.0 + ring as f32 * 0.6);
            let bend = dice(-9.0, 9.0);
            if t + 1.0 + lean < TURNS {
                alley(spiral(t), spiral(t + 1.0 + lean), bend, 3.4);
            }
        }
    }
    for (t, r) in [
        (0.78, 30.0),
        (1.36, 38.0),
        (1.93, 32.0),
        (2.3, 34.0),
        (2.71, 42.0),
        (3.2, 36.0),
        (3.67, 40.0),
        (4.2, 38.0),
        (4.55, 32.0),
    ] {
        squares.push((spiral(t), r));
    }
    for (i, t) in [4.72f32, 4.9, 5.07, 5.26, 5.43, TURNS]
        .into_iter()
        .enumerate()
    {
        let foot = if i == 5 { end } else { spiral(t) };
        ramps.push([foot + foot.normalize() * 150.0, foot]);
    }

    let mut all = Vec::new();
    for (line, half) in &streets {
        for w in line.windows(2) {
            all.push(Slot {
                a: w[0],
                b: w[1],
                half: *half,
                deep: [1.0; 2],
            });
        }
    }
    all.extend(squares.iter().map(|&(c, r)| Slot {
        a: c,
        b: c,
        half: r,
        deep: [1.0; 2],
    }));
    // Level for the last stretch, where they open on the street.
    all.extend(ramps.iter().map(|&[a, b]| Slot {
        a,
        b,
        half: 6.0,
        deep: [0.0, 1.18],
    }));
    let mut near: HashMap<IVec2, Vec<u16>> = HashMap::new();
    for (i, s) in all.iter().enumerate() {
        let reach = s.half + HOUSE_M + 24.0;
        let lo = ((s.a.min(s.b) - reach) / BUCKET_M).floor().as_ivec2();
        let hi = ((s.a.max(s.b) + reach) / BUCKET_M).floor().as_ivec2();
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                near.entry(IVec2::new(x, y)).or_default().push(i as u16);
            }
        }
    }
    Slots {
        streets,
        ramps,
        squares,
        all,
        near,
    }
}

pub(crate) fn slots() -> &'static Slots {
    static SLOTS: OnceLock<Slots> = OnceLock::new();
    SLOTS.get_or_init(lay_out)
}

impl Slots {
    fn around(&self, p: Vec2) -> impl Iterator<Item = &Slot> {
        let key = (p / BUCKET_M).floor().as_ivec2();
        (self.near.get(&key).into_iter().flatten()).map(|&i| &self.all[i as usize])
    }

    /// Distance to the nearest street, negative on it. Large where none is near.
    pub(crate) fn street(&self, p: Vec2) -> f32 {
        self.around(p)
            .map(|s| s.at(p).0 - s.half)
            .fold(99.0, f32::min)
    }
}

/// How deep the streets lie under the fields, deeper towards the pit.
pub(crate) fn depth(p: Vec2) -> f32 {
    18.5 - 7.5 * smoothstep(PIT_M, 1_050.0, p.length())
}

/// Whether a parcel of the plain is sown; fewer of them are towards the rim.
pub(crate) fn sown(p: Vec2) -> bool {
    let warp = Vec2::new((p.y / 90.0).sin(), (p.x / 110.0).cos()) * 9.0;
    let q = (p + warp) / Vec2::new(64.0, 46.0);
    let (cell, at) = (q.floor(), q - q.floor());
    let chance = u64_to_f32(hash2(0x5EDD_A302, cell.x as i64, cell.y as i64));
    let path = at.x < 0.045 || at.y < 0.06;
    !path && chance > 0.06 + 0.94 * smoothstep(1_060.0, FIELDS_M, p.length())
}

pub(crate) struct Cut {
    /// Below the fields.
    pub depth: f32,
    /// Distance to the rock face, negative in the street.
    pub edge: f32,
}

/// The slot at `p` from the centre.
pub(crate) fn cut(p: Vec2, cell_m: f32) -> Cut {
    let mut out = Cut {
        depth: 0.0,
        edge: 99.0,
    };
    let near = 1.0 - smoothstep(9.0, 36.0, cell_m);
    if near <= 0.0 || p.length() > FIELDS_M {
        return out;
    }
    let face = 1.2f32.max(cell_m * 1.2);
    for s in slots().around(p) {
        let (d, deep) = s.at(p);
        let edge = d - s.half - HOUSE_M;
        let down = (1.0 - smoothstep(0.0, face, edge)) * deep;
        out.depth = out.depth.max(down * depth(p) * near);
        out.edge = out.edge.min(edge);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_street_reaches_the_long_one_and_ramps_lead_up() {
        let s = slots();
        assert!(s.all.len() < u16::MAX as usize);
        let (long, half) = &s.streets[0];
        let to_long = |p: Vec2| {
            long.windows(2)
                .map(|w| {
                    let slot = Slot {
                        a: w[0],
                        b: w[1],
                        half: *half,
                        deep: [1.0; 2],
                    };
                    slot.at(p).0
                })
                .fold(f32::MAX, f32::min)
        };
        for (line, _) in &s.streets[1..] {
            assert!(to_long(*line.last().unwrap()) < 12.0);
        }
        for (c, _) in &s.squares[1..] {
            assert!(to_long(*c) < 1.0);
        }
        for [up, foot] in &s.ramps {
            assert!(cut(*up, 1.0).depth < 0.5 && to_long(*foot) < 1.0);
            let mut last = 0.0;
            for i in 0..=110 {
                let d = cut(up.lerp(*foot, i as f32 / 110.0), 1.0).depth;
                assert!(
                    (d - last).abs() < 0.5,
                    "a step in a ramp: {last} to {d}, {i} {up} {foot}"
                );
                last = d;
            }
        }
    }
}
