//! Bandbacks in their pens. They graze, and now and then one goes to another spot.
//!
//! A beast cannot walk backwards or turn where it stands, so it tries its whole way beforehand and only goes where it
//! touches neither the fence nor another.

use std::f32::consts::TAU;

use glam::{DVec2, Vec2};
use roshar_figure::beast::Beast;

use crate::figures::{Figure, chance};

/// Where beasts are kept: a rectangle inside its fence.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pen {
    pub mid: DVec2,
    pub yaw: f32,
    pub half: Vec2,
    pub most: u32,
    /// Of the beasts.
    pub size: f32,
}

impl Pen {
    /// In its own frame.
    fn own(&self, p: DVec2) -> Vec2 {
        Vec2::from_angle(-self.yaw).rotate((p - self.mid).as_vec2())
    }

    pub fn holds(&self, p: DVec2, edge: f32) -> bool {
        (self.own(p).abs() - self.half).max_element() < -edge
    }

    fn spot(&self, x: f32, y: f32) -> DVec2 {
        let p = Vec2::new(x * 2.0 - 1.0, y * 2.0 - 1.0) * (self.half - 1.7 * self.size);
        self.mid + Vec2::from_angle(self.yaw).rotate(p).as_dvec2()
    }
}

/// Half as wide as a beast with its legs, and how far the middles of its ends are from its own, for size 1.
const WIDE: f32 = 0.78;
const LONG: f64 = 1.15;
/// Seconds between the places of a way that are looked at.
const EVERY: f32 = 0.25;

fn body(b: &Beast) -> [DVec2; 3] {
    let ahead = DVec2::from_angle(b.yaw as f64) * LONG * b.size as f64;
    [b.pos + ahead, b.pos, b.pos - ahead]
}

fn touch(a: &[DVec2; 3], b: &[DVec2; 3], far: f32) -> bool {
    a.iter()
        .any(|p| b.iter().any(|q| p.distance(*q) < far as f64))
}

struct Grazer {
    beast: Beast,
    goal: Option<DVec2>,
    /// What is left of its way, the next place last.
    way: Vec<[DVec2; 3]>,
    /// Seconds to the next place, and until it wants to go.
    next: f32,
    wait: f32,
    turn: u32,
}

/// One step towards a goal; false once it is there.
fn step(b: &mut Beast, goal: DVec2, dt: f32) -> bool {
    let off = (goal - b.pos).as_vec2();
    let there = off.length() < 0.6 * b.size;
    if there {
        b.advance(0.0, b.yaw, dt);
        return b.speed > 0.0;
    }
    b.advance(0.55, off.to_angle(), dt);
    true
}

pub(crate) struct Herd {
    pub pen: Pen,
    beasts: Vec<Grazer>,
}

impl Herd {
    pub fn new(pen: Pen, seed: u32) -> Self {
        let mut beasts: Vec<Grazer> = Vec::new();
        let many = pen.most - (chance(seed, 1) * pen.most as f32 * 0.5) as u32;
        for k in 0..60 {
            if beasts.len() as u32 == many {
                break;
            }
            let luck = |n: u32| chance(seed, 10 + 8 * k + n);
            let size = pen.size * (0.90 + 0.16 * luck(3));
            let seed = seed.wrapping_add(k * 7_001);
            let one = Beast::standing(pen.spot(luck(0), luck(1)), luck(2) * TAU, size, seed);
            let own = body(&one);
            let far = 2.0 * WIDE * pen.size + 0.3;
            if own.iter().all(|p| pen.holds(*p, WIDE * size))
                && beasts.iter().all(|b| !touch(&own, &body(&b.beast), far))
            {
                beasts.push(Grazer {
                    beast: one,
                    goal: None,
                    way: Vec::new(),
                    next: 0.0,
                    wait: 12.0 * luck(4),
                    turn: 0,
                });
            }
        }
        Self { pen, beasts }
    }

    pub fn update(&mut self, dt: f32) {
        for k in 0..self.beasts.len() {
            let g = &mut self.beasts[k];
            if let Some(goal) = g.goal {
                g.next -= dt;
                if g.next < 0.0 {
                    g.next += EVERY;
                    g.way.pop();
                }
                if !step(&mut g.beast, goal, dt) {
                    (g.goal, g.wait) = (None, 6.0 + 30.0 * chance(g.beast.seed, 100 + g.turn));
                    g.way.clear();
                }
                continue;
            }
            g.beast.advance(0.0, g.beast.yaw, dt);
            g.wait -= dt;
            if g.wait < 0.0 {
                g.turn += 1;
                g.wait = 1.0;
                let (seed, turn) = (g.beast.seed, 3 * g.turn);
                let goal = (self.pen).spot(chance(seed, turn + 200), chance(seed, turn + 201));
                if let Some(way) = self.way(k, goal) {
                    let g = &mut self.beasts[k];
                    (g.goal, g.way, g.next) = (Some(goal), way, EVERY);
                }
            }
        }
    }

    /// Where a beast would be on its way to a goal, if nothing is in its way.
    fn way(&self, k: usize, goal: DVec2) -> Option<Vec<[DVec2; 3]>> {
        let mut b = self.beasts[k].beast;
        if b.pos.distance(goal) < 2.0 * b.size as f64 {
            return None;
        }
        let mut way = Vec::new();
        for _ in 0..300 {
            let goes = (0..5).fold(true, |_, _| step(&mut b, goal, EVERY / 5.0));
            let own = body(&b);
            if !own.iter().all(|p| self.pen.holds(*p, WIDE * b.size)) {
                return None;
            }
            let others = self.beasts.iter().enumerate().filter(|(j, _)| *j != k);
            for (_, o) in others {
                // Wherever others may be until then.
                let far = WIDE * (b.size + o.beast.size) + 0.1;
                let stands = body(&o.beast);
                let mut there = o.way.iter().chain([&stands]);
                if there.any(|there| touch(&own, there, far)) {
                    return None;
                }
            }
            way.push(own);
            if !goes {
                way.reverse();
                return Some(way);
            }
        }
        None
    }

    pub fn figures(&self) -> impl Iterator<Item = Figure> {
        self.beasts.iter().map(|g| Figure::drawing(g.beast, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_herd_moves_about_without_touching() {
        for (half, most, size) in [
            (Vec2::new(19.8, 17.8), 7, 1.0),
            (Vec2::new(6.4, 5.0), 2, 0.8),
        ] {
            let mut gone = 0.0;
            for seed in 0..6 {
                let pen = Pen {
                    mid: DVec2::new(1.0e6, 2.0e6),
                    yaw: 0.4 * seed as f32,
                    half,
                    most,
                    size,
                };
                let mut herd = Herd::new(pen, seed);
                assert!(!herd.beasts.is_empty());
                for n in 0..60 * 300 {
                    // Frames are not even.
                    let dt = [0.011, 0.016, 0.034][n % 3];
                    herd.update(dt);
                    for (k, a) in herd.beasts.iter().enumerate() {
                        gone += (a.beast.speed * dt) as f64;
                        let own = body(&a.beast);
                        assert!(own.iter().all(|p| pen.holds(*p, 0.5 * size)));
                        for b in &herd.beasts[..k] {
                            let far = 1.9 * WIDE * a.beast.size.min(b.beast.size);
                            assert!(!touch(&own, &body(&b.beast), far), "{seed}: {k} touches");
                        }
                    }
                }
            }
            println!("{half}: {gone:.0} m in all");
            assert!(gone > 100.0);
        }
    }
}
