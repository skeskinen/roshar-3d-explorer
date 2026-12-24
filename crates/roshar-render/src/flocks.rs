//! Sheetwings over the coasts. Each flock goes round a place at the shore on a way that only depends on the time, so
//! nothing of it is kept but how far it has fled from a storm.

use std::{collections::HashMap, f64::consts::TAU};

use glam::{DVec2, DVec3, Vec3};
use roshar_figure::sheetwing::Sheetwing;
use roshar_pack::{Ground, WorldPack};

use crate::{
    Weather,
    figures::{Figure, chance},
};

/// Every square with a coast may have a flock.
const SQUARE_M: f64 = 2_000.0;
const FAR_M: f64 = 1_800.0;
/// The two circles of which their way is made, metres, and radians in a second.
const WIDE: (f64, f64) = (240.0, 0.040);
const NARROW: (f64, f64) = (75.0, -0.050);
/// How long it takes to flee from a storm, and how far they go then.
const FLIGHT_S: f32 = 45.0;
const FLIGHT_M: f64 = 2_600.0;

type Square = (i32, i32);

struct Flock {
    home: DVec2,
    /// Of the middle of their way.
    height: f64,
    seed: u32,
    many: u32,
}

impl Flock {
    fn new(world: &WorldPack, square: Square) -> Option<Self> {
        let seed = (square.0 as u32).wrapping_mul(0xC2B2_AE35)
            ^ (square.1 as u32).wrapping_mul(0x27D4_EB2F);
        if chance(seed, 1) > 0.85 {
            return None;
        }
        let corner = DVec2::new(square.0 as f64, square.1 as f64);
        let home = (0..16)
            .map(|k| {
                let [x, y] = [2, 3].map(|n| chance(seed, n + 2 * k) as f64);
                (corner + DVec2::new(x, y)) * SQUARE_M
            })
            .find(|p| {
                let site = roshar_gen::site(world, *p);
                let shallow = site.ground == Ground::PurelakeWater && chance(seed, 43) < 0.4;
                (shallow || (-350.0..60.0).contains(&site.shore_m)) && site.chasm == 0.0
            })?;
        // Over the highest place on their way, with its houses.
        let round = (0..60).map(|k| {
            let way = DVec2::from_angle(TAU * k as f64 / 20.0);
            let far = [0.5, 0.9, 1.3][k / 20] * WIDE.0;
            roshar_gen::sample_height(world, home + way * far)
        });
        let top = round.fold(roshar_pack::SEA_LEVEL_M, f32::max) as f64;
        Some(Self {
            home,
            height: top + 38.0 + 14.0 * chance(seed, 40) as f64,
            seed,
            many: 5 + (chance(seed, 41) * 8.0) as u32,
        })
    }

    /// Where the first of them is at a time. All of them follow it.
    fn way(&self, time: f64) -> DVec3 {
        let start = chance(self.seed, 42) as f64 * TAU;
        let turn = [1.0, -1.0][(self.seed >> 7) as usize % 2];
        let round =
            |(far, speed): (f64, f64)| DVec2::from_angle(turn * (speed * time + start + far)) * far;
        let up = 9.0 * (time * 0.11 + start).sin() + 4.0 * (time * 0.23 + start * 2.0).sin();
        (self.home + round(WIDE) + round(NARROW)).extend(self.height + up)
    }

    fn one(&self, k: u32, time: f64) -> Sheetwing {
        let seed = self.seed.wrapping_add(k * 6_151);
        let luck = |n: u32| chance(seed, 50 + n) as f64;
        // A loose wedge: each a little later than the one before, and to the side.
        let rank = k.div_ceil(2) as f64;
        let side = [1.0, -1.0][k as usize % 2] * rank;
        let time = time - 0.36 * rank - 0.12 * luck(0);
        let drift = |n: u32, seconds: f64| (time / seconds * TAU + TAU * luck(n)).sin();
        let place = |t: f64| {
            let [a, b, c] = [-0.4, 0.0, 0.4].map(|d| self.way(t + d));
            let ahead = (c - a).truncate().normalize();
            let off = ahead.perp() * (2.9 * side + 0.7 * drift(1, 7.0));
            let bend = ahead.perp_dot((c + a - 2.0 * b).truncate()) / 0.16;
            (
                b + off.extend(0.5 * drift(2, 5.0) + 0.25 * rank),
                c - a,
                bend,
            )
        };
        let (pos, ahead, bend) = place(time);
        // Beating for some seconds, then a glide. It works harder on its way up.
        let climb = ahead.z / ahead.truncate().length();
        let works = 0.5 + 0.5 * (0.7 * drift(3, 11.0) + 0.5 * drift(4, 4.7)) + 3.0 * climb;
        Sheetwing {
            pos,
            yaw: ahead.truncate().to_angle() as f32,
            climb: climb.atan() as f32,
            bank: (1.3 * bend / 9.8).atan() as f32,
            beat: ((time * 0.95 + luck(5)).fract() * TAU) as f32,
            effort: works.clamp(0.08, 1.0) as f32,
            size: 0.8 + 0.35 * luck(6) as f32,
            seed,
        }
    }

    /// Whether one calls between two times, and which.
    fn cries(&self, from: f64, to: f64) -> Option<u32> {
        const EVERY: f64 = 2.7;
        let n = (to / EVERY).floor();
        let luck = |k: u32| chance(self.seed ^ n as u32, 60 + k);
        let at = (n + 0.9 * luck(0) as f64) * EVERY;
        (at > from && at <= to && luck(1) < 0.45).then(|| (luck(2) * self.many as f32) as u32)
    }
}

#[derive(Default)]
pub(crate) struct Flocks {
    squares: HashMap<Square, Option<Flock>>,
    time: Option<f32>,
    /// 1 when all have fled.
    fled: Option<f32>,
    pub figures: Vec<Figure>,
    /// When and where one called lately.
    cries: Vec<(f32, DVec3)>,
}

impl Flocks {
    pub fn set_world(&mut self) {
        self.squares.clear();
    }

    pub fn cries(&self, eye: DVec3, when: (f32, f32)) -> impl Iterator<Item = Vec3> + '_ {
        (self.cries.iter())
            .filter(move |(t, _)| *t > when.0 && *t <= when.1)
            .map(move |(_, at)| (*at - eye).as_vec3())
    }

    /// As in `Wild`, squares are looked over one each time, or all at once to `settle`.
    pub fn update(
        &mut self,
        world: &WorldPack,
        eye: DVec3,
        weather: &Weather,
        time: f32,
        settle: bool,
    ) {
        self.figures.clear();
        let before = self.time.replace(time).unwrap_or(time);
        let dt = (time - before).clamp(0.0, 0.5);
        (self.cries).retain(|(t, _)| (0.0..1.0).contains(&(time - t)));
        let storm = weather.highstorm > 0.2;
        let goal = storm as u8 as f32;
        let fled = self.fled.get_or_insert(goal);
        *fled += (goal - *fled).clamp(-dt / FLIGHT_S, dt / FLIGHT_S);
        let fled = *fled;
        let here = eye.truncate();
        if fled >= 1.0 || eye.z - world.sample_macro_height(here).max(0.0) as f64 > FAR_M {
            return;
        }
        let low = ((here - FAR_M) / SQUARE_M).floor().as_ivec2();
        let high = ((here + FAR_M) / SQUARE_M).floor().as_ivec2();
        self.squares.retain(|k, _| {
            (low.x - 1..=high.x + 1).contains(&k.0) && (low.y - 1..=high.y + 1).contains(&k.1)
        });
        let mut new = (low.x..=high.x)
            .flat_map(|x| (low.y..=high.y).map(move |y| (x, y)))
            .filter(|k| !self.squares.contains_key(k))
            .collect::<Vec<_>>();
        new.truncate(if settle { usize::MAX } else { 1 });
        for k in new {
            self.squares.insert(k, Flock::new(world, k));
        }
        // Storms come out of the east, all but one, and they go before the wind.
        let away = match weather.storm {
            crate::Storm::Ever => DVec3::X,
            _ => DVec3::NEG_X,
        };
        let away = (away * FLIGHT_M + DVec3::Z * 60.0) * (fled as f64).powi(2);
        let mut near: Vec<(&Square, &Flock)> = (self.squares.iter())
            .filter_map(|(k, f)| Some((k, f.as_ref()?)))
            .filter(|(_, f)| f.home.distance(here) < FAR_M)
            .collect();
        near.sort_by_key(|(k, _)| **k);
        for (_, flock) in near {
            let cry = flock.cries(before as f64, time as f64);
            for k in 0..flock.many {
                let mut one = flock.one(k, time as f64);
                one.pos += away;
                if cry == Some(k) {
                    self.cries.push((time, one.pos));
                }
                self.figures.push(Figure::sheetwing(one));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// They fly forwards at a fair speed, lean into their turns, and keep some distance.
    #[test]
    fn flocks_fly() {
        for seed in 0..20 {
            let flock = Flock {
                home: DVec2::new(3.0e6, 1.0e6),
                height: 60.0,
                seed: seed * 40_503,
                many: 12,
            };
            let mut calls = 0;
            for n in 0..2_000 {
                let time = n as f64 * 0.1;
                calls += flock.cries(time - 0.1, time).is_some() as u32;
                let all: Vec<Sheetwing> = (0..12).map(|k| flock.one(k, time)).collect();
                for (k, a) in all.iter().enumerate() {
                    let b = flock.one(k as u32, time + 0.05);
                    let way = (b.pos - a.pos) / 0.05;
                    let speed = way.length();
                    assert!((3.5..22.0).contains(&speed), "{speed} m/s");
                    let ahead = DVec2::from_angle(a.yaw as f64);
                    assert!(way.truncate().normalize().dot(ahead) > 0.95);
                    let left = ahead.perp_dot(DVec2::from_angle(b.yaw as f64));
                    assert!(a.bank.abs() < 0.9 && left * a.bank as f64 >= -1e-3);
                    for c in &all[..k] {
                        assert!(a.pos.distance(c.pos) > 1.2, "{}", a.pos.distance(c.pos));
                    }
                }
            }
            assert!((15..60).contains(&calls), "{calls} calls");
        }
    }
}
