//! Carts and travellers on the roads near the camera, and crews that practise with a bridge near the warcamps.
//!
//! They keep to the right, wait for those before them, and turn round where a road ends or goes through water.

use std::collections::HashSet;

use glam::{DVec2, Vec2};
use roshar_figure::{Act, Look, State, Wish, beast::Beast};
use roshar_pack::{WorldPack, polygon_distance};

use crate::crowd::deserted;
use crate::figures::{BRIDGE_M, Figure, Folk, Kind, bearers, chance};

/// They are about within this distance.
const FAR: f64 = 450.0;
/// One in every so many metres near a town, and fewer in the country.
const APART: f64 = 85.0;
const TOWN_M: f64 = 3_500.0;
const COUNTRY: i32 = 4;
/// A cart keeps this far from the middle of the next, from its front.
const GAP_M: f64 = 6.6;

/// Streets begin this far outside the walls.
const DOOR_M: f32 = 42.0;

struct Road {
    points: Vec<DVec2>,
    /// Way from the start to each point.
    at: Vec<f64>,
    /// Width of the stretch from each point on.
    wide: Vec<f64>,
    /// Whether that is a street, which is known to be free.
    street: Vec<bool>,
}

impl Road {
    #[cfg(test)]
    fn new(points: &[DVec2], width: f64) -> Self {
        Self::joined(points.iter().map(|p| (*p, width, false)))
    }

    /// From points, and the width and kind of what follows them.
    fn joined(points: impl IntoIterator<Item = (DVec2, f64, bool)>) -> Self {
        let mut road = Self {
            points: Vec::new(),
            at: Vec::new(),
            wide: Vec::new(),
            street: Vec::new(),
        };
        for (p, wide, street) in points {
            let last = road.points.last().zip(road.at.last());
            let at = last.map_or(0.0, |(q, at)| at + q.distance(p));
            if road.at.last().is_some_and(|before| at - before < 0.1) {
                continue;
            }
            road.points.push(p);
            road.at.push(at);
            road.wide.push(wide);
            road.street.push(street);
        }
        road
    }

    /// The point before `s` metres.
    fn before(&self, s: f64) -> usize {
        self.at
            .partition_point(|a| *a <= s)
            .clamp(1, self.points.len() - 1)
            - 1
    }

    /// How far to the right one keeps there.
    fn aside(&self, s: f64) -> f64 {
        (self.wide[self.before(s)] * 0.24).min(2.6)
    }

    fn long(&self) -> f64 {
        self.at[self.at.len() - 1]
    }

    /// Place and direction after `s` metres.
    fn point(&self, s: f64) -> (DVec2, DVec2) {
        let i = self.before(s);
        let (a, b) = (self.points[i], self.points[i + 1]);
        let way = (b - a).normalize_or(DVec2::X);
        (a + way * (s - self.at[i]), way)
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

/// Shoulders of the bearers above the ground.
const SHOULDER_M: f32 = 1.465;
/// Before the middle of a bridge its leader runs.
const LEAD_M: f64 = BRIDGE_M as f64 + 2.4;

/// Men who run with a bridge on their shoulders.
struct Crew {
    pos: DVec2,
    yaw: f32,
    speed: f32,
    men: Vec<Figure>,
    /// Height of the shoulders over the middle, and how it tilts.
    level: Option<(f32, f32)>,
}

impl Crew {
    fn new(pos: DVec2, yaw: f32, speed: f32, folk: Folk, seed: u32) -> Self {
        let men = bearers().enumerate().map(|(k, b)| {
            let seed = seed.wrapping_add(k as u32 * 6_007);
            let at = pos + Vec2::from_angle(yaw).rotate(b).as_dvec2();
            let state = State::going(at, yaw, speed, chance(seed, 5) as f64, seed);
            let mut man = Figure::new(Kind::Townsman, folk, state).doing(Act::Haul);
            // One beam rests on all of them.
            man.body.height_m = 1.75 + 0.02 * (chance(seed, 8) - 0.5);
            man
        });
        Self {
            pos,
            yaw,
            speed,
            men: men.collect(),
            level: None,
        }
    }

    fn advance(&mut self, pace: f32, yaw: f32, ground: &impl Fn(DVec2) -> f32, dt: f32) {
        let off = (yaw - self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        // Slowly round a bend, where those at the ends have to keep up.
        let pace = pace * off.cos().max(0.25);
        self.speed += ((pace - self.speed) * 2.0).clamp(-1.2, 0.8) * dt;
        let most = 0.35 * (self.speed / 0.4).min(1.0);
        let turn = off.clamp(-most, most);
        self.yaw += turn * dt;
        let ahead = Vec2::from_angle(self.yaw);
        self.pos += (ahead * self.speed * dt).as_dvec2();
        for (b, man) in bearers().zip(&mut self.men) {
            let place = ahead.rotate(b);
            let off = (self.pos + place.as_dvec2() - man.state.pos).as_vec2();
            let velocity = ahead * self.speed + place.perp() * turn + off * 2.5;
            let near = self.speed < 0.05 && off.length() < 0.06;
            let wish = Wish {
                velocity: if near { Vec2::ZERO } else { velocity },
                yaw: self.yaw,
                look: Look::Ahead,
                act: Act::Haul,
            };
            man.state.advance(&man.body, &wish, ground, dt);
        }
        let half = ahead.as_dvec2() * 3.1;
        let (front, back) = (ground(self.pos + half), ground(self.pos - half));
        let want = (
            0.5 * (front + back) + SHOULDER_M,
            ((front - back) / 6.2).atan(),
        );
        let is = self.level.get_or_insert(want);
        let near = 1.0 - (-dt / 0.15).exp();
        *is = (is.0 + (want.0 - is.0) * near, is.1 + (want.1 - is.1) * near);
    }
}

/// A cart with its driver, a crew with its leader, or someone on foot.
struct Party {
    slot: (usize, i32),
    s: f64,
    /// 1 along the road, -1 back.
    way: f64,
    pace: f32,
    cart: Option<Beast>,
    crew: Option<Crew>,
    walker: Figure,
    /// Seconds that it has waited for someone in its way.
    waited: f32,
}

impl Party {
    fn new(road: &Road, slot: (usize, i32), s: f64, folk: Folk, camp: bool) -> Self {
        let seed = (slot.0 as u32 * 7_717) ^ (slot.1 as u32).wrapping_mul(0x9E37_79B9);
        let way = if chance(seed, 1) < 0.5 { 1.0 } else { -1.0 };
        let (at, dir) = road.point(s);
        let dir = dir * way;
        let yaw = dir.to_angle() as f32;
        let at = at - dir.perp() * road.aside(s);
        let crew = camp && chance(seed, 9) < 0.25;
        let cart = (!crew && chance(seed, 2) < 0.55).then(|| {
            let mut b = Beast::standing(at, yaw, 0.94 + 0.12 * chance(seed, 3), seed);
            b.speed = 0.8;
            b
        });
        let pace = match cart {
            _ if crew => 2.0 + 0.5 * chance(seed, 4),
            Some(_) => 0.75 + 0.2 * chance(seed, 4),
            None => 1.1 + 0.35 * chance(seed, 4),
        };
        let crew = crew.then(|| Crew::new(at, yaw, pace, folk, seed));
        let place = match (&cart, &crew) {
            (Some(b), _) => beside(b),
            (_, Some(c)) => at + DVec2::from_angle(c.yaw as f64) * LEAD_M,
            _ => at,
        };
        let state = State::going(place, yaw, pace, chance(seed, 5) as f64, seed);
        let kind = if chance(seed, 6) < 0.6 {
            Kind::Townsman
        } else {
            Kind::Townswoman
        };
        let act = match chance(seed, 7) {
            _ if cart.is_some() || crew.is_some() => Act::Nothing,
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
            walker: match crew {
                Some(_) => Figure::new(Kind::Guard, folk, state),
                None => Figure::new(kind, folk, state).doing(act),
            },
            crew,
            waited: 0.0,
        }
    }

    fn pos(&self) -> DVec2 {
        match (&self.cart, &self.crew) {
            (Some(b), _) => b.pos,
            (_, Some(c)) => c.pos,
            _ => self.walker.state.pos,
        }
    }

    fn moving(&self) -> f32 {
        let cart = self.cart.map(|b| b.speed);
        cart.or(self.crew.as_ref().map(|c| c.speed))
            .unwrap_or(self.walker.state.velocity.length())
    }

    /// Direction, and how far its front is before its middle, if it takes up the road.
    fn front(&self) -> Option<(f32, f64)> {
        let cart = self.cart.map(|b| (b.yaw, 2.9));
        cart.or(self.crew.as_ref().map(|c| (c.yaw, LEAD_M + 1.5)))
    }

    fn step(
        &mut self,
        road: &Road,
        blocked: bool,
        clear: &impl Fn(&Road, f64) -> bool,
        ground: &impl Fn(DVec2) -> f32,
        dt: f32,
    ) {
        let pos = self.pos();
        let (at, dir) = road.point(self.s);
        self.s += (pos - at).dot(dir);
        let open = |way: f64| {
            let s = self.s + way * 9.0;
            (0.0..road.long()).contains(&s) && clear(road, s)
        };
        if !open(self.way) && open(-self.way) {
            self.way = -self.way;
        }
        // Nobody waits for ever.
        self.waited = if blocked { self.waited + dt } else { 0.0 };
        let stands = !open(self.way) || (0.01..12.0).contains(&self.waited);
        let pace = if stands { 0.0 } else { self.pace };
        // Corners of streets are tight.
        let street = road.street[road.before(self.s)];
        let (to, dir) = road.point(self.s + self.way * if street { 3.2 } else { 6.0 });
        // Those on foot leave room for carts.
        let edge = match self.front() {
            Some(_) => 0.0,
            None if street => 0.7,
            None => 1.5,
        };
        let to = to - dir.perp() * self.way * (road.aside(self.s) + edge);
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
        if let Some(c) = &mut self.crew {
            c.advance(pace, yaw, ground, dt);
            let ahead = Vec2::from_angle(c.yaw);
            let off = (c.pos + ahead.as_dvec2() * LEAD_M - state.pos).as_vec2();
            wish.velocity = (ahead * c.speed + off).clamp_length_max(3.5);
            if c.speed < 0.05 && off.length() < 0.25 {
                wish.velocity = Vec2::ZERO;
            }
            wish.yaw = c.yaw;
        }
        state.advance(&self.walker.body, &wish, ground, dt);
    }
}

fn beside(b: &Beast) -> DVec2 {
    let ahead = DVec2::from_angle(b.yaw as f64);
    b.pos + ahead * 1.45 * b.size as f64 + ahead.perp() * 1.05
}

fn go(
    parties: &mut [Party],
    roads: &[Road],
    someone: &impl Fn(DVec2) -> bool,
    clear: &impl Fn(&Road, f64) -> bool,
    ground: &impl Fn(DVec2) -> f32,
    dt: f32,
) {
    struct Taken {
        slot: (usize, i32),
        way: f64,
        s: f64,
        /// From its front to its tail.
        body: [DVec2; 2],
    }
    let taken: Vec<Taken> = (parties.iter())
        .filter_map(|p| {
            let (yaw, far) = p.front()?;
            let ahead = DVec2::from_angle(yaw as f64);
            let tail = p.cart.map_or(p.pos() - ahead * far, |b| b.cart - ahead);
            Some(Taken {
                slot: p.slot,
                way: p.way,
                s: p.s,
                body: [p.pos() + ahead, tail],
            })
        })
        .collect();
    for p in parties {
        let blocked = p.front().is_some_and(|(yaw, far)| {
            let front = p.pos() + DVec2::from_angle(yaw as f64) * far;
            let next = |c: &Taken| {
                let ahead = (c.s - p.s) * p.way;
                let same =
                    c.slot.0 == p.slot.0 && c.way == p.way && (0.0..GAP_M + far).contains(&ahead);
                let [a, b] = c.body;
                let t = ((front - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                c.slot != p.slot && (same || a.lerp(b, t).distance(front) < 1.8)
            };
            someone(front) || taken.iter().any(next)
        });
        p.step(&roads[p.slot.0], blocked, clear, ground, dt);
    }
}

/// The roads up to the walls of the towns, and on through these along their streets.
fn ways(world: &WorldPack) -> Vec<Road> {
    type Line = Vec<(DVec2, f64, bool)>;
    let mut lines: Vec<Line> = Vec::new();
    // Ends at a wall, as line and whether it is the last point.
    let mut open: Vec<(usize, bool)> = Vec::new();
    for road in world.roads.iter().filter(|r| r.points.len() > 1) {
        let wide = road.width_m as f64;
        let mut line: Line = Vec::new();
        let mut cut = false;
        for w in road.points.windows(2) {
            let (a, b) = (w[0], w[1]);
            let long = a.distance(b);
            let near = (world.cities.iter()).filter(|c| {
                let to = c.center;
                let t = ((to - a).dot(b - a) / (long * long).max(1e-6)).clamp(0.0, 1.0);
                c.wall.len() > 2 && a.lerp(b, t).distance(to) < 4_000.0
            });
            let near: Vec<_> = near.collect();
            let steps = if near.is_empty() {
                1
            } else {
                (long / 5.0).ceil().max(1.0) as i32
            };
            for k in 0..steps {
                let p = a.lerp(b, k as f64 / steps as f64);
                let inside = (near.iter())
                    .any(|c| polygon_distance(&c.wall, (p - c.center).as_vec2()) < DOOR_M);
                if !inside {
                    if cut {
                        open.push((lines.len(), false));
                    }
                    cut = false;
                    // Points between are only there to find the wall.
                    if k == 0 || line.is_empty() {
                        line.push((p, wide, false));
                    }
                } else if !cut {
                    cut = true;
                    if !line.is_empty() {
                        line.push((p, wide, false));
                        open.push((lines.len(), true));
                        lines.push(std::mem::take(&mut line));
                    }
                }
            }
        }
        if !cut {
            line.extend(road.points.last().map(|p| (*p, wide, false)));
            lines.push(line);
        }
    }
    let outside = lines.len();
    lines.extend(world.streets.iter().map(|s| {
        let wide = s.width_m as f64;
        s.points.iter().map(|p| (*p, wide, true)).collect()
    }));
    // What follows each end, if anything.
    let mut next = vec![[None; 2]; lines.len()];
    let end = |(n, last): (usize, bool)| {
        let line: &Line = &lines[n];
        line[if last { line.len() - 1 } else { 0 }].0
    };
    for from in open.into_iter().filter(|o| lines[o.0].len() > 1) {
        let free = (outside..lines.len()).flat_map(|n| [(n, false), (n, true)]);
        let near = (free.filter(|e| next[e.0][e.1 as usize].is_none()))
            .map(|e| (e, end(e).distance(end(from))))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((to, _)) = near.filter(|n| n.1 < 32.0) {
            next[from.0][from.1 as usize] = Some(to);
            next[to.0][to.1 as usize] = Some(from);
        }
    }
    let mut done = vec![false; lines.len()];
    let mut roads = Vec::new();
    // From the ends that lead nowhere first; what is left goes round.
    let ends = (0..lines.len()).flat_map(|n| [(n, false), (n, true)]);
    let (first, rest): (Vec<_>, Vec<_>) = ends.partition(|e| next[e.0][e.1 as usize].is_none());
    for start in first.into_iter().chain(rest) {
        let mut at = Some(start);
        let mut line: Line = Vec::new();
        while let Some((n, last)) = at.filter(|a| !done[a.0]) {
            done[n] = true;
            if last {
                line.extend(lines[n].iter().rev());
            } else {
                line.extend(&lines[n]);
            }
            at = next[n][!last as usize];
        }
        if line.len() > 1 {
            roads.push(Road::joined(line));
        }
    }
    roads.retain(|r| r.points.len() > 1);
    roads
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
            let men = p.crew.iter().flat_map(|c| c.men.iter());
            (beast.chain(men.map(|m| m.state.pos))).chain([p.walker.state.pos])
        })
    }

    /// Places before the carts that others should leave, and which way these come.
    pub fn ways(&self) -> impl Iterator<Item = (DVec2, Vec2)> + '_ {
        self.parties.iter().flat_map(|p| {
            let front = p.front().filter(|_| p.moving() > 0.1 || p.waited > 0.0);
            front.into_iter().flat_map(move |(yaw, far)| {
                let ahead = Vec2::from_angle(yaw);
                let at = move |k: i32| p.pos() + ahead.as_dvec2() * (far + 1.6 * k as f64);
                (0..4).map(move |k| (at(k), ahead))
            })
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
        let roads = self.roads.get_or_insert_with(|| ways(world));
        self.parties.retain(|p| p.pos().distance(here) < FAR + 60.0);
        let clear = |road: &Road, s: f64| {
            if road.street[road.before(s)] {
                return true;
            }
            let p = road.point(s).0;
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
                    if deserted(world, p) {
                        continue;
                    }
                    let room = |s: f64| (0.0..road.long()).contains(&s) && clear(road, s);
                    if (k % COUNTRY == 0 || town(p)) && (-1..=1).all(|e| room(s + e as f64 * 9.0)) {
                        let camps = &mut world.warcamps.iter();
                        let camp = camps.any(|c| c.center.distance(p) < 1_500.0);
                        self.parties.push(Party::new(road, (n, k), s, folk, camp));
                    }
                }
            }
        }
        go(&mut self.parties, roads, &someone, &clear, ground, dt);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn figures(&self, about: f32) -> impl Iterator<Item = Figure> + '_ {
        let up = move |p: &&Party| chance(p.walker.state.seed, 46) < about;
        self.parties.iter().filter(up).flat_map(|p| {
            let cart = p.cart.map(|b| Figure::drawing(b, true));
            let crew = p.crew.iter().flat_map(|c| {
                let (z, pitch) = c.level.unwrap_or_default();
                let on = Figure::bridge(c.pos.extend(z as f64), c.yaw, pitch, p.walker.state.seed);
                c.men.iter().copied().chain(c.level.map(|_| on))
            });
            cart.into_iter().chain(crew).chain([p.walker])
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
            .map(|k| Party::new(&road, (0, k), k as f64 * long / 6.0, Folk::East, k == 2))
            .collect();
        assert!(all.iter().any(|p| p.cart.is_some()) && all.iter().any(|p| p.way < 0.0));
        let roads = [road];
        // A river near the end.
        let clear = |road: &Road, s: f64| road.point(s).0.x < 300.0;
        let (mut gone, mut off, mut near) = (0.0, 0.0f64, f64::MAX);
        let (mut crews, mut out) = (0, 0.0f64);
        for _ in 0..30 * 400 {
            let before: Vec<DVec2> = all.iter().map(|p| p.pos()).collect();
            go(&mut all, &roads, &|_| false, &clear, &|_| 0.0, 1.0 / 30.0);
            for (p, b) in all.iter().zip(&before) {
                gone += p.pos().distance(*b);
                let (at, dir) = roads[0].point(p.s);
                off = off.max((p.pos() - at).dot(dir.perp()).abs());
                if let Some(c) = &p.crew {
                    crews += 1;
                    let at = |b: Vec2| c.pos + Vec2::from_angle(c.yaw).rotate(b).as_dvec2();
                    for (b, man) in bearers().zip(&c.men) {
                        out = out.max(at(b).distance(man.state.pos));
                    }
                }
                if let Some(b) = &p.cart {
                    let to = p.walker.state.pos.distance(beside(b));
                    assert!(to < 3.0, "the driver is {to} m from the beast");
                    for q in all.iter().filter(|q| q.slot != p.slot) {
                        near = near.min(q.pos().distance(b.pos));
                    }
                }
            }
        }
        println!(
            "{gone:.0} m on the way, up to {off:.1} m off the middle, {near:.1} m apart, men {out:.2} m off"
        );
        assert!(crews > 0 && out < 0.35);
        assert!(gone > 5.0 * 400.0 * 0.6 && off < 5.0 && near > 1.2);
    }

    #[test]
    fn carts_go_through_the_streets_of_towns() {
        let Some(world) = crate::real_world() else {
            return;
        };
        for (name, off) in [
            ("Kholinar", DVec2::new(-60.0, -160.0)),
            ("Azimir", DVec2::new(150.0, 60.0)),
            ("Valath", DVec2::new(-100.0, 40.0)),
        ] {
            let town = world.cities.iter().find(|c| c.settlement == name).unwrap();
            let here = town.center + off;
            let mut traffic = Traffic::default();
            let (mut worst, mut gone, mut stood, mut all) = (f64::MIN, 0.0, 0, 0);
            let (mut near, mut moments) = (0, 0);
            for _ in 0..30 * 300 {
                let before: Vec<_> = traffic.parties.iter().map(|p| (p.slot, p.pos())).collect();
                traffic.update(&world, here, Folk::East, |_| false, &|_| 0.0, 1.0 / 30.0);
                let roads = traffic.roads.as_ref().unwrap();
                let carts: Vec<_> = traffic
                    .parties
                    .iter()
                    .filter(|p| p.cart.is_some())
                    .collect();
                for p in &carts {
                    let road = &roads[p.slot.0];
                    let i = road.before(p.s);
                    let old = before.iter().find(|b| b.0 == p.slot);
                    let step = old.map_or(0.0, |b| b.1.distance(p.pos()));
                    all += 1;
                    gone += step;
                    stood += (step < 1e-3) as u32;
                    // They swing out where they turn round.
                    if road.street[i] && (12.0..road.long() - 12.0).contains(&p.s) {
                        let (at, dir) = road.point(p.s);
                        let off = (p.pos() - at).dot(dir.perp()).abs();
                        let out = off + 0.8 - road.wide[i] * 0.5;
                        if out > worst {
                            worst = out;
                        }
                    }
                    let b = p.cart.unwrap();
                    for q in carts.iter().filter(|q| q.slot < p.slot) {
                        let o = q.cart.unwrap();
                        let ends =
                            [b.pos, b.cart].map(|x| x.distance(o.pos).min(x.distance(o.cart)));
                        moments += 1;
                        near += (ends[0].min(ends[1]) < 1.5) as u32;
                    }
                }
            }
            println!(
                "{name}: {:.0} carts, {:.2} m/s, {:.0} % standing, {worst:.2} m beyond the free way, {near} of {moments} too near",
                all as f64 / 9_000.0,
                gone / all as f64 * 30.0,
                100.0 * stood as f64 / all as f64
            );
            assert!(all > 9_000 * 5 && gone / all as f64 * 30.0 > 0.7);
            assert!(worst < 0.5 && near * 1_000 < moments);
        }
    }
}
