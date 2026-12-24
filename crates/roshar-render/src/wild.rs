//! Tarnbacks in open country, in groups of a few. Each group keeps to a wide circle that was looked over beforehand:
//! level, dry and far from people. Which ones there are only depends on the world.

use std::{collections::HashMap, f64::consts::TAU};

use glam::{DVec2, DVec3};
use roshar_figure::tarnback::{REACH, Tarnback};
use roshar_pack::{Ground, WorldPack};

use crate::{
    Weather,
    figures::{Figure, chance},
};

/// Every square of the land may have one group.
const SQUARE_M: f64 = 4_000.0;
/// How far away they are kept.
const FAR_M: f64 = 3_200.0;
/// Of the circle in which a group goes about.
const ROOM_M: f64 = 120.0;
const PACE: f32 = 1.15;

type Square = (i32, i32);

struct Grazer {
    is: Tarnback,
    goal: DVec2,
    /// Seconds that it stays where it is.
    wait: f32,
    turn: u32,
}

struct Group {
    home: DVec2,
    all: Vec<Grazer>,
}

/// Whether a group can live around a place.
fn suits(world: &WorldPack, home: DVec2) -> bool {
    let quiet = |s: &roshar_pack::Settlement| {
        s.pos.distance(home) > 1_200.0 + 6.0 * (s.population as f64).sqrt()
    };
    if !world.settlements.iter().all(quiet) {
        return false;
    }
    let rings = [(0.0, 1), (0.55, 6), (1.1, 10), (3.0, 10)];
    rings.into_iter().enumerate().all(|(k, (share, many))| {
        (0..many).all(|i| {
            let way = DVec2::from_angle(TAU * (i as f64 + 0.5 * k as f64) / many as f64);
            let at = home + way * share * ROOM_M;
            let site = roshar_gen::site(world, at);
            let wild = matches!(
                site.ground,
                Ground::Cremstone
                    | Ground::Shale
                    | Ground::HighlandRock
                    | Ground::SteppeSoil
                    | Ground::Sand
            );
            if share > 2.0 {
                // Nobody's fields either.
                return !matches!(
                    site.ground,
                    Ground::Farmland | Ground::Cobble | Ground::Road | Ground::TroddenEarth
                );
            }
            let rise = |d: DVec2| (roshar_gen::sample_height(world, at + d) - site.height).abs();
            wild && site.chasm == 0.0
                && site.shore_m > 40.0
                && site.canopy < 0.45
                && rise(DVec2::X * 9.0).max(rise(DVec2::Y * 9.0)) < 1.4
        })
    })
}

impl Group {
    fn new(world: &WorldPack, square: Square, storm: bool) -> Option<Self> {
        let seed = (square.0 as u32).wrapping_mul(0x9E37_79B1)
            ^ (square.1 as u32).wrapping_mul(0x85EB_CA77);
        if chance(seed, 1) > 0.4 {
            return None;
        }
        let corner = DVec2::new(square.0 as f64, square.1 as f64);
        let home = (0..5)
            .map(|k| {
                let [x, y] = [2, 3].map(|n| 0.1 + 0.8 * chance(seed, n + 2 * k) as f64);
                (corner + DVec2::new(x, y)) * SQUARE_M
            })
            .find(|p| suits(world, *p))?;
        Some(Self::at(home, seed, storm))
    }

    fn at(home: DVec2, seed: u32, storm: bool) -> Self {
        let many = 2 + (chance(seed, 20) * 2.99) as u32;
        let round = chance(seed, 21) as f64;
        let all = (0..many)
            .map(|k| {
                let luck = |n: u32| chance(seed, 40 + 10 * k + n);
                let way = DVec2::from_angle(TAU * (round + k as f64 / many as f64));
                let at = home + way * ROOM_M * (0.30 + 0.35 * luck(0) as f64);
                // The last of a large group is a young one.
                let size = match k {
                    3 => 0.45,
                    _ => 0.85 + 0.25 * luck(1),
                };
                let own = seed.wrapping_add(7_919 * k);
                let mut is = Tarnback::standing(at, luck(2) * TAU as f32, size, own);
                let walks = luck(3) < 0.6;
                if storm {
                    is.down = 1.0;
                } else if walks {
                    is.speed = PACE;
                }
                Grazer {
                    is,
                    goal: at + DVec2::from_angle(is.yaw as f64) * 30.0,
                    wait: if walks { 0.0 } else { 40.0 * luck(4) },
                    turn: 0,
                }
            })
            .collect();
        Self { home, all }
    }

    fn step(&mut self, storm: bool, dt: f32) {
        for k in 0..self.all.len() {
            let others = self.all.iter().enumerate().filter(|(l, _)| *l != k);
            let me = &self.all[k];
            let (pos, size) = (me.is.pos, me.is.size);
            let room = |o: &Grazer| (REACH * (size + o.is.size)) as f64 + 1.0;
            let ahead = DVec2::from_angle(me.is.yaw as f64);
            // Another stands in its way.
            let blocked = others.clone().any(|(_, o)| {
                let way = o.is.pos - pos;
                way.length() < room(o) + 2.0 && way.dot(ahead) > 0.2 * way.length()
            });
            let off = me.goal - pos;
            let mut new = None;
            if me.wait <= 0.0 && (off.length() < 6.0 || blocked) {
                let seed = me.is.seed;
                let turn = me.turn + 1;
                let luck = |n: u32| chance(seed, 200 + 12 * turn + n);
                // Somewhere that is free, and not behind it.
                new = (0..5).find_map(|n| {
                    let way = DVec2::from_angle(TAU * luck(n) as f64);
                    let to = self.home + way * ROOM_M * (0.2 + 0.7 * luck(n + 5) as f64);
                    let far = to.distance(pos) > 25.0 && (to - pos).dot(ahead) > -15.0;
                    let free = (others.clone())
                        .all(|(_, o)| to.distance(o.is.pos).min(to.distance(o.goal)) > room(o));
                    (far && free).then_some(to)
                });
                let wait = if blocked { 4.0 } else { 8.0 + 45.0 * luck(11) };
                let me = &mut self.all[k];
                (me.turn, me.wait) = (turn, wait);
                me.goal = new.unwrap_or(me.goal);
            }
            let me = &mut self.all[k];
            me.wait -= dt;
            let goes = me.wait <= 0.0 && new.is_none();
            let yaw = match goes {
                true => (me.goal - pos).as_vec2().to_angle(),
                false => me.is.yaw,
            };
            me.is.advance(if goes { PACE } else { 0.0 }, yaw, storm, dt);
        }
    }
}

#[derive(Default)]
pub(crate) struct Wild {
    squares: HashMap<Square, Option<Group>>,
    time: Option<f32>,
    pub figures: Vec<Figure>,
}

impl Wild {
    pub fn set_world(&mut self) {
        self.squares.clear();
    }

    /// Go on to `time`. All squares are looked over at once if it is to `settle`, else one each time.
    pub fn update(
        &mut self,
        world: &WorldPack,
        eye: DVec3,
        weather: &Weather,
        time: f32,
        settle: bool,
    ) {
        self.figures.clear();
        let dt = self.time.map_or(0.0, |t| time - t).clamp(0.0, 0.1);
        self.time = Some(time);
        let here = eye.truncate();
        if eye.z - world.sample_macro_height(here) as f64 > FAR_M {
            return;
        }
        let storm = weather.highstorm > 0.25;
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
            self.squares.insert(k, Group::new(world, k, storm));
        }
        let mut near: Vec<(&Square, &mut Group)> = (self.squares.iter_mut())
            .filter_map(|(k, g)| Some((k, g.as_mut()?)))
            .filter(|(_, g)| g.home.distance(here) < FAR_M)
            .collect();
        // Always in the same order, since the figures are followed by it.
        near.sort_by_key(|(k, _)| **k);
        for (_, group) in near {
            group.step(storm, dt);
            let all = group.all.iter().map(|g| Figure::tarnback(g.is));
            self.figures.extend(all);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// They keep out of each other's way and in their circle, go about, and lie down in a storm.
    #[test]
    fn groups_go_about() {
        for x in 0..40 {
            let mut group = Group::at(DVec2::new(1_000.0, 500.0), 77_777 * x, false);
            let start: Vec<DVec2> = group.all.iter().map(|g| g.is.pos).collect();
            let mut far = 0.0f64;
            for _ in 0..30 * 400 {
                group.step(false, 1.0 / 30.0);
                for (k, a) in group.all.iter().enumerate() {
                    far = far.max(a.is.pos.distance(start[k]));
                    assert!(a.is.pos.distance(group.home) < 1.15 * ROOM_M);
                    for b in &group.all[..k] {
                        // Legs of two may be side by side, their shells not.
                        let least = 4.5 * (a.is.size + b.is.size) as f64;
                        assert!(a.is.pos.distance(b.is.pos) > least, "square {x}");
                    }
                }
            }
            assert!(far > 50.0, "nobody of square {x} goes further than {far}");
            for _ in 0..30 * 30 {
                group.step(true, 1.0 / 30.0);
            }
            assert!(group.all.iter().all(|g| g.is.down == 1.0));
        }
    }
}
