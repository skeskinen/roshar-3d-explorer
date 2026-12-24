//! Carts and travellers on the roads near the camera.
//!
//! They keep to the right, wait for those before them, and turn round where a road ends or goes through water.

use std::collections::HashSet;

use glam::{DVec2, Vec2};
use roshar_figure::{Act, Look, State, Wish, beast::Beast};
use roshar_pack::{CityPlan, WorldPack, polygon_distance};

use crate::figures::{Figure, Folk, Kind, chance};

/// They are about within this distance.
const FAR: f64 = 450.0;
/// One in every so many metres near a town, and fewer in the country.
const APART: f64 = 85.0;
const TOWN_M: f64 = 3_500.0;
const COUNTRY: i32 = 4;
/// A cart keeps this far from the next, from middle to middle.
const GAP_M: f64 = 9.5;

struct Road {
    points: Vec<DVec2>,
    /// Way from the start to each point.
    at: Vec<f64>,
    width: f64,
}

impl Road {
    fn new(points: &[DVec2], width: f64) -> Self {
        let mut at = vec![0.0];
        for w in points.windows(2) {
            at.push(at[at.len() - 1] + w[0].distance(w[1]));
        }
        Self {
            points: points.to_vec(),
            at,
            width,
        }
    }

    fn long(&self) -> f64 {
        self.at[self.at.len() - 1]
    }

    /// Place and direction after `s` metres.
    fn point(&self, s: f64) -> (DVec2, DVec2) {
        let i = self.at.partition_point(|a| *a <= s);
        let i = i.clamp(1, self.points.len() - 1);
        let (a, b) = (self.points[i - 1], self.points[i]);
        let way = (b - a).normalize_or(DVec2::X);
        (a + way * (s - self.at[i - 1]), way)
    }

    /// Stretches within `far` of a place.
    fn near(&self, p: DVec2, far: f64) -> impl Iterator<Item = (f64, f64)> + '_ {
        (0..self.points.len() - 1).filter_map(move |i| {
            let (a, long) = (self.points[i], self.at[i + 1] - self.at[i]);
            let way = (self.points[i + 1] - a) / long.max(1e-6);
            let along = (p - a).dot(way);
            let aside = (p - a - way * along).length();
            let half = (far * far - aside * aside).max(0.0).sqrt();
            let (from, to) = ((along - half).max(0.0), (along + half).min(long));
            (half > 0.0 && from < to).then(|| (self.at[i] + from, self.at[i] + to))
        })
    }
}

/// A cart with its driver, or someone on foot.
struct Party {
    slot: (usize, i32),
    s: f64,
    /// 1 along the road, -1 back.
    way: f64,
    pace: f32,
    cart: Option<Beast>,
    walker: Figure,
    /// Seconds that it has waited for someone in its way.
    waited: f32,
}

impl Party {
    fn new(road: &Road, slot: (usize, i32), s: f64, folk: Folk) -> Self {
        let seed = (slot.0 as u32 * 7_717) ^ (slot.1 as u32).wrapping_mul(0x9E37_79B9);
        let way = if chance(seed, 1) < 0.5 { 1.0 } else { -1.0 };
        let (at, dir) = road.point(s);
        let dir = dir * way;
        let yaw = dir.to_angle() as f32;
        let at = at - dir.perp() * aside(road);
        let cart = (chance(seed, 2) < 0.55).then(|| {
            let mut b = Beast::standing(at, yaw, 0.94 + 0.12 * chance(seed, 3), seed);
            b.speed = 0.8;
            b
        });
        let pace = match cart {
            Some(_) => 0.75 + 0.2 * chance(seed, 4),
            None => 1.1 + 0.35 * chance(seed, 4),
        };
        let place = cart.map_or(at, |b| beside(&b));
        let state = State::going(place, yaw, pace, chance(seed, 5) as f64, seed);
        let kind = if chance(seed, 6) < 0.6 {
            Kind::Townsman
        } else {
            Kind::Townswoman
        };
        let act = match chance(seed, 7) {
            _ if cart.is_some() => Act::Nothing,
            x if x < 0.3 => Act::Sack,
            x if x < 0.55 => Act::Basket,
            _ => Act::Nothing,
        };
        Self {
            slot,
            s,
            way,
            pace,
            cart,
            walker: Figure::new(kind, folk, state).doing(act),
            waited: 0.0,
        }
    }

    fn pos(&self) -> DVec2 {
        self.cart.map_or(self.walker.state.pos, |b| b.pos)
    }

    fn step(
        &mut self,
        road: &Road,
        blocked: bool,
        clear: &impl Fn(DVec2) -> bool,
        ground: &impl Fn(DVec2) -> f32,
        dt: f32,
    ) {
        let pos = self.pos();
        let (at, dir) = road.point(self.s);
        self.s += (pos - at).dot(dir);
        let open = |way: f64| {
            let s = self.s + way * 9.0;
            (0.0..road.long()).contains(&s) && clear(road.point(s).0)
        };
        if !open(self.way) && open(-self.way) {
            self.way = -self.way;
        }
        // Nobody waits for ever.
        self.waited = if blocked { self.waited + dt } else { 0.0 };
        let stands = !open(self.way) || (0.01..12.0).contains(&self.waited);
        let pace = if stands { 0.0 } else { self.pace };
        let (to, dir) = road.point(self.s + self.way * 6.0);
        // Those on foot leave room for carts.
        let edge = if self.cart.is_some() { 0.0 } else { 1.5 };
        let to = to - dir.perp() * self.way * (aside(road) + edge);
        let yaw = (to - pos).as_vec2().to_angle();
        let state = &mut self.walker.state;
        let mut wish = Wish {
            velocity: Vec2::from_angle(yaw) * pace,
            yaw,
            look: Look::Ahead,
            act: state.act,
        };
        if let Some(b) = &mut self.cart {
            b.advance(pace, yaw, dt);
            // Beside the head.
            let off = (beside(b) - state.pos).as_vec2();
            let ahead = Vec2::from_angle(b.yaw);
            wish.velocity = (ahead * b.speed + off * 1.2).clamp_length_max(2.2);
            if b.speed < 0.05 && off.length() < 0.25 {
                wish.velocity = Vec2::ZERO;
            }
            wish.yaw = b.yaw;
        }
        state.advance(&self.walker.body, &wish, ground, dt);
    }
}

fn aside(road: &Road) -> f64 {
    (road.width * 0.24).min(2.6)
}

fn beside(b: &Beast) -> DVec2 {
    let ahead = DVec2::from_angle(b.yaw as f64);
    b.pos + ahead * 1.45 * b.size as f64 + ahead.perp() * 1.05
}

fn go(
    parties: &mut [Party],
    roads: &[Road],
    someone: &impl Fn(DVec2) -> bool,
    clear: &impl Fn(DVec2) -> bool,
    ground: &impl Fn(DVec2) -> f32,
    dt: f32,
) {
    // Road, direction, and way along it of all carts.
    let carts: Vec<_> = (parties.iter())
        .filter(|p| p.cart.is_some())
        .map(|p| (p.slot, p.way, p.s, p.pos()))
        .collect();
    for p in parties {
        let blocked = p.cart.is_some_and(|b| {
            let front = b.pos + DVec2::from_angle(b.yaw as f64) * 2.9;
            let next = |c: &((usize, i32), f64, f64, DVec2)| {
                let ahead = (c.2 - p.s) * p.way;
                let same = c.0.0 == p.slot.0 && c.1 == p.way && (0.0..GAP_M).contains(&ahead);
                c.0 != p.slot && (same || c.3.distance(front) < 1.8)
            };
            someone(front) || carts.iter().any(next)
        });
        p.step(&roads[p.slot.0], blocked, clear, ground, dt);
    }
}

#[derive(Default)]
pub(crate) struct Traffic {
    roads: Option<Vec<Road>>,
    parties: Vec<Party>,
}

impl Traffic {
    /// Places that people keep away from.
    pub fn bodies(&self) -> impl Iterator<Item = DVec2> + '_ {
        self.parties.iter().flat_map(|p| {
            let beast = p.cart.into_iter().flat_map(|b| {
                let ahead = DVec2::from_angle(b.yaw as f64);
                let mid = (b.cart + b.pos) * 0.5;
                [b.pos + ahead, b.pos, b.pos - ahead, mid, b.cart]
            });
            beast.chain([p.walker.state.pos])
        })
    }

    /// Move everyone on. `someone` tells whether a person stands at a place.
    pub fn update(
        &mut self,
        world: &WorldPack,
        here: DVec2,
        folk: Folk,
        someone: impl Fn(DVec2) -> bool,
        ground: &impl Fn(DVec2) -> f32,
        dt: f32,
    ) {
        let roads = self.roads.get_or_insert_with(|| {
            let real = world.roads.iter().filter(|r| r.points.len() > 1);
            real.map(|r| Road::new(&r.points, r.width_m as f64))
                .collect()
        });
        self.parties.retain(|p| p.pos().distance(here) < FAR + 60.0);
        // Roads are drawn straight on through walled cities, whose streets they do not know.
        let walled = |p: DVec2| {
            let near = |c: &&CityPlan| c.center.distance(p) < 6_000.0 && !c.wall.is_empty();
            (world.cities.iter().filter(near))
                .any(|c| polygon_distance(&c.wall, (p - c.center).as_vec2()) < 6.0)
        };
        let clear = |p: DVec2| {
            if walled(p) {
                return false;
            }
            let at = |d: DVec2| roshar_gen::dry_ground(world, p + d);
            let around = [DVec2::X, DVec2::NEG_X, DVec2::Y, DVec2::NEG_Y];
            let Some(z) = at(DVec2::ZERO) else {
                return false;
            };
            around
                .iter()
                .all(|d| at(d * 3.0).is_some_and(|y| (y - z).abs() < 0.17 * 3.0))
        };
        let town = |p: DVec2| {
            let near = |at: DVec2| at.distance(p) < TOWN_M;
            world.settlements.iter().any(|s| near(s.pos))
                || world.warcamps.iter().any(|c| near(c.center))
        };
        let there: HashSet<_> = self.parties.iter().map(|p| p.slot).collect();
        for (n, road) in roads.iter().enumerate() {
            for (from, to) in road.near(here, FAR) {
                for k in (from / APART).ceil() as i32..=(to / APART).floor() as i32 {
                    if there.contains(&(n, k)) {
                        continue;
                    }
                    let s = (k as f64 + 0.6 * chance(k as u32, 900 + n as u32) as f64) * APART;
                    let p = road.point(s).0;
                    let room = |s: f64| (0.0..road.long()).contains(&s) && clear(road.point(s).0);
                    if (k % COUNTRY == 0 || town(p)) && (-1..=1).all(|e| room(s + e as f64 * 9.0)) {
                        self.parties.push(Party::new(road, (n, k), s, folk));
                    }
                }
            }
        }
        if dt > 0.0 {
            go(&mut self.parties, roads, &someone, &clear, ground, dt);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn figures(&self, about: f32) -> impl Iterator<Item = Figure> + '_ {
        let up = move |p: &&Party| chance(p.walker.state.seed, 46) < about;
        self.parties.iter().filter(up).flat_map(|p| {
            let cart = p.cart.map(|b| Figure::drawing(b, true));
            cart.into_iter().chain([p.walker])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carts_keep_to_the_road_and_out_of_each_other() {
        let road = Road::new(
            &[
                DVec2::ZERO,
                DVec2::new(120.0, 0.0),
                DVec2::new(190.0, 90.0),
                DVec2::new(330.0, 100.0),
            ],
            8.0,
        );
        let long = road.long();
        let mut all: Vec<Party> = (1..6)
            .map(|k| Party::new(&road, (0, k), k as f64 * long / 6.0, Folk::East))
            .collect();
        assert!(all.iter().any(|p| p.cart.is_some()) && all.iter().any(|p| p.way < 0.0));
        let roads = [road];
        // A river near the end.
        let clear = |p: DVec2| p.x < 300.0;
        let (mut gone, mut off, mut near) = (0.0, 0.0f64, f64::MAX);
        for _ in 0..30 * 400 {
            let before: Vec<DVec2> = all.iter().map(|p| p.pos()).collect();
            go(&mut all, &roads, &|_| false, &clear, &|_| 0.0, 1.0 / 30.0);
            for (p, b) in all.iter().zip(&before) {
                gone += p.pos().distance(*b);
                let (at, dir) = roads[0].point(p.s);
                off = off.max((p.pos() - at).dot(dir.perp()).abs());
                if let Some(b) = &p.cart {
                    let to = p.walker.state.pos.distance(beside(b));
                    assert!(to < 3.0, "the driver is {to} m from the beast");
                    for q in all.iter().filter(|q| q.slot != p.slot) {
                        near = near.min(q.pos().distance(b.pos));
                    }
                }
            }
        }
        println!("{gone:.0} m on the way, up to {off:.1} m off the middle, {near:.1} m apart");
        assert!(gone > 5.0 * 400.0 * 0.6 && off < 5.0 && near > 1.2);
    }
}
