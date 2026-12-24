//! Exploring on foot: a figure that walks, runs, leaps and flies, stopped and carried by what it meets, and the camera behind it.

use std::{cell::RefCell, collections::HashMap, sync::Arc};

use glam::{DVec2, DVec3, Vec2};
use roshar_pack::{Material, WorldPack};
use roshar_render::{
    View,
    figure::{Act, Follower, Pose, State, Wish},
    figures::Figure,
    obstacles::{Obstacles, STEP_M},
};

/// Metres per second.
const WALK: f64 = 1.5;
const RUN: f64 = 4.6;
const FASTEST: f64 = 9.0;
/// How fast a leap begins, and what ends it.
const LEAP: f64 = 3.9;
const GRAVITY: f64 = 9.81;
/// As fast as anyone falls.
const FALL: f64 = 52.0;
/// Who comes down faster than this goes deep into their knees.
const HARD: f64 = 7.5;
/// Flying, in the end with Shift; how fast that changes, m/s²; and how high over the ground it goes on.
const FLY: f64 = 11.0;
const RUSH: f64 = 28.0;
const FLY_PUSH: f64 = 17.0;
const HOVER_M: f64 = 0.8;
/// Ground that rises more than this for each metre is too steep to go up.
const STEEPEST: f64 = 1.15;
/// Nearer than this to the end of what is known, more is asked for.
const EDGE_M: f64 = 14.0;
/// Distances of the camera: at first, the least and the greatest. Nearer than the least it looks out of the eyes.
const BACK_M: f64 = 3.6;
const LEAST_BACK_M: f64 = 1.1;
const MOST_BACK_M: f64 = 16.0;
/// How much room the camera keeps to everything.
const LENS_M: f64 = 0.16;
/// Seconds in which the camera comes to the figure from where it was.
const COMING: f64 = 1.1;

/// What the keys ask for.
#[derive(Clone, Copy, Debug, Default)]
pub struct Steer {
    /// Forward and to the right, seen from the camera; not longer than 1.
    pub way: Vec2,
    pub runs: bool,
    /// Up or down when it flies.
    pub up: f32,
    /// The speed that the user has set, 1 at first.
    pub dial: f64,
}

/// Heights at whole metres, and whether it is too deep there to stand.
#[derive(Default)]
struct Footing(HashMap<(i32, i32), (f32, bool)>);

impl Footing {
    /// Straight between whole metres, as the terrain is drawn.
    fn at(&mut self, world: &WorldPack, there: bool, xy: DVec2) -> (f64, bool) {
        if self.0.len() > 60_000 {
            self.0.clear();
        }
        let cell = xy.floor();
        let t = (xy - cell).as_vec2();
        let mut corner = |dx: i32, dy: i32| {
            let key = (cell.x as i32 + dx, cell.y as i32 + dy);
            *(self.0.entry(key)).or_insert_with(|| {
                roshar_gen::footing(world, DVec2::new(key.0 as f64, key.1 as f64), there)
            })
        };
        let [a, b, c, d] = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
        let south = a.0 + (b.0 - a.0) * t.x;
        let north = c.0 + (d.0 - c.0) * t.x;
        let nearest = [[a, b], [c, d]][(t.y > 0.5) as usize][(t.x > 0.5) as usize];
        ((south + (north - south) * t.y) as f64, nearest.1)
    }
}

pub struct Walker {
    figure: Figure,
    follower: Follower,
    pose: Pose,
    /// Height of the feet, and how fast that changes in the air.
    z: f64,
    rise: f64,
    in_air: bool,
    /// It does not fall, and goes where it wants.
    flies: bool,
    /// The height the camera goes by, which follows the feet smoothly.
    level: f64,
    /// How far the camera is to be behind the head, and how far it is with what is in the way.
    back: f64,
    now_back: f64,
    /// Where the camera comes from, and for how long it has been coming.
    coming: Option<(View, f64)>,
    /// Where a click on the ground sends it, and since when it has come no nearer.
    goal: Option<(DVec2, f64, f64)>,
    there: bool,
    /// What it knows of its surroundings, and the world that they belong to.
    world: Arc<WorldPack>,
    place: Option<Arc<Obstacles>>,
    footing: RefCell<Footing>,
    /// How far it went in the last moment, m/s.
    pub speed: f64,
    /// Feet that came down since these were last taken: the place, what is there, and how hard, 1 in walking.
    pub steps: Vec<(DVec3, Floor, f32)>,
}

/// What a foot comes down on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Floor {
    Ground,
    Water,
    Of(Material),
}

impl Walker {
    /// Someone at the free place nearest to `at`, if there is one. `place` must be around it.
    pub fn start(
        world: &Arc<WorldPack>,
        at: DVec3,
        there: bool,
        place: Arc<Obstacles>,
        view: &View,
    ) -> Option<Self> {
        let footing = RefCell::new(Footing::default());
        let ground = |xy: DVec2| footing.borrow_mut().at(world, there, xy);
        let stand = |xy: DVec2, top: f64| {
            let (z, deep) = ground(xy);
            let floor = place.floor(xy, top).filter(|f| *f > z);
            (floor.is_some() || !deep).then(|| floor.unwrap_or(z))
        };
        // Not in some cranny, out of which there is no way.
        let open = |xy: DVec2, z: f64| {
            let ways = (0..8).filter(|k| {
                let to = xy + DVec2::from_angle(*k as f64 * std::f64::consts::FRAC_PI_4) * 0.7;
                stand(to, z + STEP_M).is_some_and(|f| (f - z).abs() < 2.0 * STEP_M)
                    && place.push(to, z).is_some_and(|p| p.distance(to) < 0.3)
            });
            ways.count() >= 4
        };
        // On what was pointed at; then on the ground around it, in growing rings.
        let rings = (0..90).map(|k| {
            let k = k as f64;
            DVec2::from_angle(k * 2.4) * (0.31 * k.sqrt() * (1.0 + k * 0.03))
        });
        let (xy, z) = rings.into_iter().find_map(|off| {
            let xy = at.truncate() + off;
            let z = stand(xy, at.z + STEP_M)?;
            let slope = [DVec2::X, DVec2::Y].map(|d| (ground(xy + d).0 - ground(xy - d).0) * 0.5);
            let free = place.push(xy, z).is_some_and(|p| p.distance(xy) < 0.02)
                && !place.is_inside(xy.extend(z + 1.0))
                && slope[0].hypot(slope[1]) < STEEPEST
                && open(xy, z);
            free.then_some((xy, z))
        })?;
        let state = State::standing(xy, view.yaw, 0x5EEC);
        let mut figure = Figure::traveller(world, state);
        figure.there = there;
        let mut follower = Follower::default();
        let pose = follower.follow(&state, &figure.body, &|_| z as f32, 0.0);
        Some(Self {
            figure,
            follower,
            pose,
            z,
            rise: 0.0,
            in_air: false,
            flies: false,
            level: z,
            back: BACK_M,
            now_back: BACK_M,
            coming: Some((*view, 0.0)),
            goal: None,
            there,
            world: Arc::clone(world),
            place: Some(place),
            footing,
            speed: 0.0,
            steps: Vec::new(),
        })
    }

    /// Where its feet are.
    #[cfg(test)]
    fn pos(&self) -> DVec3 {
        self.figure.state.pos.extend(self.z)
    }

    /// The figure to draw, unless the camera looks out of its eyes.
    pub fn drawn(&self) -> Option<(Figure, Pose)> {
        let hidden = self.now_back < 0.45 && self.coming.is_none();
        (!hidden).then_some((self.figure, self.pose))
    }

    /// The middle of the surroundings that it needs to know, when it does not know enough.
    pub fn wants_place(&self) -> Option<DVec2> {
        // Those who fly fast need to know what is ahead.
        let s = &self.figure.state;
        let ahead = if self.flies {
            (s.velocity * 0.45).clamp_length_max(12.0)
        } else {
            Vec2::ZERO
        };
        let at = s.pos + ahead.as_dvec2();
        let known = self.place.as_ref().is_some_and(|p| p.covers(at, EDGE_M));
        (!known).then(|| (at / 8.0).round() * 8.0)
    }

    pub fn give_place(&mut self, place: Arc<Obstacles>) {
        self.place = Some(place);
    }

    /// Off the ground, if it is on it. In the air it begins to fly.
    pub fn leap(&mut self) {
        if self.in_air {
            self.flies = true;
        } else if self.figure.state.sunk < 0.4 {
            (self.in_air, self.rise) = (true, LEAP);
        }
    }

    pub fn is_in_air(&self) -> bool {
        self.in_air
    }

    pub fn flies(&self) -> bool {
        self.flies
    }

    /// Fly no more, and fall. Returns false over deep water, where nobody can be let down.
    pub fn drop(&mut self, world: &WorldPack) -> bool {
        let over_water = self.floor_under_flight(world).1;
        self.flies &= over_water;
        !over_water
    }

    /// What is under someone who flies: how high it is, and whether nobody can stand there.
    fn floor_under_flight(&self, world: &WorldPack) -> (f64, bool) {
        let xy = self.figure.state.pos;
        let floor = self.support(world, xy, self.z + STEP_M);
        let (ground, deep) = self.ground(world, xy);
        let water = if self.there {
            0.0
        } else {
            roshar_pack::SEA_LEVEL_M as f64
        };
        (floor.max(water), deep && floor < ground + 0.01)
    }

    /// Bring the camera nearer or further.
    pub fn zoom(&mut self, lines: f64) {
        let back = self.back.max(LEAST_BACK_M * 0.9) * 0.86f64.powf(lines);
        self.back = if back < LEAST_BACK_M && lines > 0.0 {
            0.0
        } else {
            back.clamp(LEAST_BACK_M, MOST_BACK_M)
        };
    }

    /// Walk to where this ray meets the ground, or run if that is far. Returns false if it meets none nearby.
    pub fn go_to(&mut self, world: &WorldPack, eye: DVec3, ray: DVec3) -> bool {
        const FAR: f64 = 60.0;
        let solid = (self.place.as_ref()).and_then(|p| p.hit(eye, ray * FAR));
        let mut to = solid.map(|t| eye + ray * (t * FAR));
        for k in 1..=(FAR / 0.25) as usize {
            let p = eye + ray * (0.25 * k as f64);
            if to.is_some_and(|t| t.distance(eye) < p.distance(eye)) {
                break;
            }
            if p.z < self.ground(world, p.truncate()).0 {
                to = Some(p);
                break;
            }
        }
        let to = to.map(|p| p.truncate());
        self.goal = to.map(|p| (p, f64::INFINITY, 0.0));
        to.is_some()
    }

    fn ground(&self, world: &WorldPack, xy: DVec2) -> (f64, bool) {
        self.footing.borrow_mut().at(world, self.there, xy)
    }

    /// The ground or whatever stands on it, no higher than `top` unless the ground itself is.
    fn floor(&self, world: &WorldPack, xy: DVec2, top: f64) -> f64 {
        let z = self.ground(world, xy).0;
        let on = self.place.as_ref().and_then(|p| p.floor(xy, top));
        on.map_or(z, |f| f.max(z))
    }

    /// Under the whole width of the feet, so that nobody stands on air beside an edge that still carries.
    fn support(&self, world: &WorldPack, xy: DVec2, top: f64) -> f64 {
        let around = [DVec2::ZERO, DVec2::X, DVec2::Y, DVec2::NEG_X, DVec2::NEG_Y];
        (around.iter())
            .map(|d| self.floor(world, xy + *d * 0.12, top))
            .fold(f64::MIN, f64::max)
    }

    /// Whether it may stand at `to`, coming from `from`.
    fn may_go(&self, world: &WorldPack, from: DVec2, to: DVec2) -> bool {
        let (z, deep) = self.ground(world, to);
        let top = self.z + STEP_M;
        let on = self.place.as_ref().and_then(|p| p.floor(to, top));
        if on.is_some_and(|f| f >= z) || self.flies && z < top {
            return true;
        }
        if deep {
            // Out of it, if it got there somehow.
            return self.ground(world, from).1 && !self.in_air;
        }
        // Measured over a longer way, since one step may be tiny.
        let way = (to - from).normalize_or_zero() * 0.4;
        let ahead = self.ground(world, to + way).0;
        ahead - z < STEEPEST * 0.4 || z < self.z - STEP_M
    }

    /// Move the body from where it was to where its legs would take it, or as near as things let it.
    ///
    /// Inlined, rustc 1.97 optimizes this into something that returns `y` = 0 when every way is blocked.
    #[inline(never)]
    fn go(&self, world: &WorldPack, from: DVec2, to: DVec2) -> DVec2 {
        let Some(place) = &self.place else {
            return from;
        };
        if !place.covers(to, 1.0) {
            return from;
        }
        let way = to - from;
        let parts = (way.length() / 0.12).ceil().max(1.0);
        let step = way / parts;
        let mut at = from;
        for _ in 0..parts as usize {
            // Along what cannot be passed, if not straight on.
            for turn in [0.0f64, 0.6, -0.6, 1.2, -1.2] {
                let turned = DVec2::from_angle(turn).rotate(step) * turn.cos();
                if let Some(p) = place.push(at + turned, self.z)
                    && p.distance(at) < 0.4
                    && self.may_go(world, at, p)
                {
                    at = p;
                    break;
                }
            }
        }
        at
    }

    pub fn advance(&mut self, world: &Arc<WorldPack>, steer: &Steer, view: &mut View, dt: f64) {
        if !Arc::ptr_eq(world, &self.world) {
            self.world = Arc::clone(world);
            self.place = None;
            self.footing.take();
        }
        let before = self.figure.state;
        let body = self.figure.body;
        let ahead = Vec2::from_angle(view.yaw);
        let mut way = ahead * steer.way.x - ahead.perp() * steer.way.y;
        let mut runs = steer.runs;
        let mut lands = false;
        if way != Vec2::ZERO {
            self.goal = None;
        }
        if let Some((goal, least, since)) = &mut self.goal {
            let to = *goal - before.pos;
            let far = to.length();
            if far < *least - 0.05 {
                (*least, *since) = (far, 0.0);
            } else {
                *since += dt;
            }
            let slows = if self.flies { 9.0 } else { 0.8 };
            way = to.as_vec2().normalize_or_zero() * (far as f32 / slows).min(1.0);
            lands = self.flies && far < 6.0;
            runs |= far > 9.0;
            // Whoever flies there comes down as well.
            if far < 0.25 && !self.flies || *since > if lands { 12.0 } else { 1.0 } {
                self.goal = None;
            }
        }
        let speed = if self.flies {
            (if runs { RUSH } else { FLY } * steer.dial).clamp(3.0, RUSH)
        } else {
            (if runs { RUN } else { WALK } * steer.dial).clamp(0.5, FASTEST)
        };
        // Looking well up or down it flies there.
        let slant = view.pitch.signum() * (1.4 * (view.pitch.abs() - 0.3)).clamp(0.0, 1.4);
        let mut climb = if steer.way.x == 0.0 {
            0.0
        } else {
            steer.way.x * slant.sin()
        } as f64
            * speed
            + steer.up as f64 * speed.min(12.0);
        if self.flies {
            way *= if steer.way.x == 0.0 { 1.0 } else { slant.cos() };
            if lands {
                climb = -8.0;
            }
        }

        // Turning on the spot comes before walking off, but only just.
        let facing = Vec2::from_angle(before.yaw).dot(way.normalize_or_zero());
        let wish = Wish {
            velocity: if self.flies {
                way * speed as f32
            } else if self.in_air {
                before
                    .velocity
                    .lerp(way * speed as f32, (1.5 * dt as f32).min(1.0))
            } else {
                way * speed as f32 * (0.55 + 0.45 * facing).clamp(0.15, 1.0)
            },
            yaw: if way == Vec2::ZERO {
                before.yaw
            } else {
                way.to_angle()
            },
            act: match (self.in_air, self.flies) {
                (_, true) => Act::Fly,
                (true, _) => Act::Leap,
                _ => Act::Nothing,
            },
            ..Wish::default()
        };
        let mut state = before;
        let (z, top) = (self.z as f32, self.z + STEP_M);
        if self.in_air {
            state.advance(&body, &wish, &|_| z, dt as f32);
        } else {
            let ground = |p: DVec2| self.floor(world, p, top) as f32;
            state.advance(&body, &wish, &ground, dt as f32);
        }
        let asked = state.pos;
        state.pos = self.go(world, before.pos, asked);
        let went = (state.pos - before.pos) / dt.max(1e-6);
        self.speed = went.extend(self.rise).length();
        if state.pos.distance(asked) > 1e-4 {
            // No faster on its legs than it gets on.
            let v = went.as_vec2().clamp_length_max(state.velocity.length());
            state.velocity = v;
        }

        let floor = self.support(world, state.pos, top);
        let fell = -self.rise;
        if self.flies {
            self.figure.state.pos = state.pos;
            self.soar(world, climb, dt);
        } else if self.in_air {
            self.rise -= GRAVITY * (1.0 - (self.rise / FALL).powi(2)) * dt;
            self.z += self.rise * dt;
        }
        if self.in_air {
            // Those who fly stay over the ground, unless they want to go down.
            let down = !self.flies || climb < -0.5 && !self.floor_under_flight(world).1;
            if self.z <= floor && self.rise <= 0.0 && down {
                (self.z, self.rise, self.in_air, self.flies) = (floor, 0.0, false, false);
                self.goal = None;
                self.steps(world, state.pos, 1.0 + (fell as f32 / 4.0).min(1.5));
                let mut most = 5.0;
                if fell > HARD {
                    state.sunk = (0.4 + 0.1 * (fell - HARD) as f32).min(1.0);
                    most = 0.8;
                }
                state.velocity = state.velocity.clamp_length_max(most);
            }
        } else if floor < self.z - STEP_M {
            (self.in_air, self.rise) = (true, 0.0);
        } else {
            self.z = floor;
            if state.footfalls() != before.footfalls() {
                self.steps(world, state.pos, 0.75 + 0.2 * self.speed.min(5.0) as f32);
            }
        }
        (state.rise, state.below) = (self.rise as f32, (self.z - floor) as f32);
        self.figure.state = state;
        self.figure.floor = Some(self.z as f32);

        let (z, top) = (self.z as f32, self.z + STEP_M);
        let mut follower = std::mem::take(&mut self.follower);
        self.pose = if self.in_air || state.act.aloft() {
            follower.follow(&state, &body, &|_| z, dt as f32)
        } else {
            let ground = |p: DVec2| {
                // A foot over an edge stays level with the other one.
                let f = self.floor(world, p, top);
                if f < self.z - STEP_M { z } else { f as f32 }
            };
            follower.follow(&state, &body, &ground, dt as f32)
        };
        self.follower = follower;

        let near = if self.in_air { 30.0 } else { 11.0 };
        self.level += (self.z - self.level) * (1.0 - (-near * dt).exp());
        self.level = self.level.clamp(self.z - 1.0, self.z + 1.0);
        self.look(world, view, dt);
    }

    /// Up or down in flight, at `climb` m/s if nothing is in the way.
    fn soar(&mut self, world: &WorldPack, climb: f64, dt: f64) {
        let floor = self.floor_under_flight(world).0;
        let over = self.z - floor;
        // Gently onto the ground.
        let mut to = climb.max(-(1.6 + 2.2 * over.max(0.0)));
        if climb >= -0.5 {
            to = to.max(4.0 * (HOVER_M - over).min(1.5));
        }
        // Enough to brake for the ground.
        let push = FLY_PUSH.max(self.rise * self.rise / over.max(0.3));
        self.rise += ((to - self.rise) / 0.15).clamp(-push, push) * dt;
        let up = self.rise * dt;
        let head = self.figure.state.pos.extend(self.z + 1.5);
        let room = DVec3::Z * (up + 0.1);
        if up > 0.0 && (self.place.as_ref()).is_some_and(|p| p.free(head, head + room, 0.2) < 1.0) {
            self.rise = 0.0;
            return;
        }
        self.z = (self.z + up).max(floor);
    }

    /// A foot comes down, this hard.
    fn steps(&mut self, world: &WorldPack, xy: DVec2, hard: f32) {
        /// More than anybody forgets to take.
        const MOST: usize = 8;
        let ground = self.ground(world, xy).0;
        let on = (self.place.as_ref()).and_then(|p| p.floor_of(xy, self.z + 0.05));
        let floor = match on {
            Some((z, material)) if z > ground + 0.01 => Floor::Of(material),
            _ if ground < roshar_pack::SEA_LEVEL_M as f64 - 0.05 && !self.there => Floor::Water,
            _ => Floor::Ground,
        };
        if self.steps.len() < MOST {
            self.steps.push((xy.extend(self.z), floor, hard));
        }
    }

    /// Put the camera behind the figure, where nothing is between them.
    fn look(&mut self, world: &WorldPack, view: &mut View, dt: f64) {
        let scale = self.figure.body.scale() as f64;
        let pos = self.figure.state.pos;
        let fwd = view.forward().as_dvec3();
        let eyes = pos.extend(self.level + 1.60 * scale);
        let far = self.back;
        let aside =
            view.right().as_dvec3() * 0.38 * (far / BACK_M).min(1.0) * view.aspect.min(1.3) as f64
                / 1.3;
        // Who flies fast lies in the air.
        let head = 1.52 - 0.4 * self.figure.state.lean.clamp(0.0, 1.0) as f64;
        let aim =
            pos.extend(self.level + head * scale) + aside * self.free(world, eyes, eyes + aside);
        let free = self.free(world, aim, aim - fwd * far) * far;
        let to = if self.back == 0.0 { 0.0 } else { free };
        // In at once, so that no wall comes between them, and out at leisure.
        let pace = if to < self.now_back && self.back > 0.0 {
            1.0
        } else {
            1.0 - (-5.0 * dt).exp()
        };
        self.now_back += (to - self.now_back) * pace;
        // Out of the eyes the view does not nod with every step.
        let eye = if self.now_back < 0.45 {
            eyes + fwd.with_z(0.0).normalize_or_zero() * 0.12
        } else {
            aim - fwd * self.now_back
        };
        view.eye = match &mut self.coming {
            Some((from, time)) => {
                *time += dt;
                let t = (*time / COMING).min(1.0);
                let t = t * t * (3.0 - 2.0 * t);
                let way = from.eye.lerp(eye, t);
                if t >= 1.0 {
                    self.coming = None;
                }
                way
            }
            None => eye,
        };
    }

    /// The share of the way that a camera can go.
    fn free(&self, world: &WorldPack, from: DVec3, to: DVec3) -> f64 {
        let share = (self.place.as_ref()).map_or(1.0, |p| p.free(from, to, LENS_M));
        let parts = (from.distance(to) / 0.4).ceil().max(1.0) as usize;
        let under = (1..=parts).find(|k| {
            let p = from.lerp(to, *k as f64 / parts as f64);
            p.z < self.ground(world, p.truncate()).0 + 0.25
        });
        under.map_or(share, |k| share.min((k - 1) as f64 / parts as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    const DT: f64 = 1.0 / 60.0;

    fn view(at: DVec3, yaw: f32) -> View {
        View {
            eye: at + DVec3::Z * 10.0,
            yaw,
            pitch: -0.2,
            fov: 1.0,
            aspect: 1.7,
            time: 0.0,
        }
    }

    struct Walk {
        world: Arc<WorldPack>,
        walker: Walker,
        view: View,
    }

    impl Walk {
        fn start(xy: DVec2, there: bool, yaw: f32) -> Option<Self> {
            let world = crate::built_world()?;
            let at = xy.extend(roshar_gen::footing(&world, xy, there).0 as f64);
            let place = Arc::new(Obstacles::build(&world, xy, there));
            let top = place.floor(xy, at.z + 40.0).unwrap_or(at.z).max(at.z);
            let mut view = view(at, yaw);
            let walker = Walker::start(&world, at.with_z(top), there, place, &view)
                .expect("no room to stand");
            view.pitch = -0.2;
            Some(Self {
                world,
                walker,
                view,
            })
        }

        fn step(&mut self, way: Vec2, runs: bool) {
            self.steer(way, runs, 0.0);
        }

        fn steer(&mut self, way: Vec2, runs: bool, up: f32) {
            let steer = Steer {
                way,
                runs,
                up,
                dial: 1.0,
            };
            (self.walker).advance(&self.world, &steer, &mut self.view, DT);
            if let Some(mid) = self.walker.wants_place() {
                let place = Obstacles::build(&self.world, mid, self.walker.there);
                self.walker.give_place(Arc::new(place));
            }
        }
    }

    /// Hither and thither through towns, camps, fields and trees, never into anything.
    #[test]
    fn wanders_without_getting_stuck_or_into_walls() {
        const PLACES: [(&str, f64, f64, bool); 9] = [
            ("Kholinar", 4_107_632.0, 1_700_768.0, false),
            ("Dalinar's camp", 4_362_240.0, 970_752.0, false),
            ("Azimir", 1_937_408.0, 1_126_400.0, false),
            ("Kharbranth", 3_083_650.0, 839_800.0, false),
            ("Thaylen City", 3_157_150.0, 472_000.0, false),
            ("Rall Elorim", 1_615_500.0, 2_635_500.0, false),
            ("Urithiru", 2_420_736.0, 1_257_472.0, false),
            ("Celebrant", 4_018_640.0, 1_205_790.0, true),
            ("Lasting Integrity", 1_914_200.0, 688_340.0, true),
        ];
        for (name, x, y, there) in PLACES {
            let Some(mut w) = Walk::start(DVec2::new(x, y), there, 0.3) else {
                return;
            };
            let (mut jump, mut far, mut still, mut inside, mut seen) = (0.0f64, 0.0f64, 0, 0, 0);
            let start = w.walker.pos();
            let mut eye = w.view.eye;
            let mut worst = 0.0f64;
            for frame in 0..60 * 40 {
                if frame % 240 == 0 {
                    w.view.yaw += 2.4;
                }
                let before = w.walker.pos();
                w.step(Vec2::X, frame % 480 >= 240);
                let now = w.walker.pos();
                jump = jump.max(if w.walker.in_air {
                    0.0
                } else {
                    (now.z - before.z).abs()
                });
                far = far.max(now.distance(start));
                still += (w.walker.speed < 0.05) as u32;
                if frame > 90 {
                    worst = worst.max(w.view.eye.distance(eye));
                }
                eye = w.view.eye;
                let place = w.walker.place.as_ref().unwrap();
                inside += place.is_inside(now + DVec3::Z * 1.0) as u32;
                // Nothing but air around the camera.
                seen += place.is_inside(w.view.eye) as u32;
            }
            println!(
                "{name}: {far:.0} m away, still {still}, inside {inside}, camera inside {seen}, \
                 steps up to {jump:.2} m, camera moves {worst:.2} m"
            );
            assert_eq!(inside, 0, "{name}");
        }
    }

    /// Fast through towns and a mountain range of a tower, over the sea and back, without going into anything.
    #[test]
    fn flies_between_houses_and_lands() {
        const PLACES: [(&str, f64, f64); 4] = [
            ("Kholinar", 4_107_632.0, 1_700_768.0),
            ("Kharbranth", 3_083_650.0, 839_800.0),
            ("Urithiru", 2_420_736.0, 1_256_700.0),
            ("a chasm", 4_385_240.0, 974_502.0),
        ];
        for (name, x, y) in PLACES {
            let Some(mut w) = Walk::start(DVec2::new(x, y), false, 0.3) else {
                return;
            };
            w.walker.leap();
            w.step(Vec2::ZERO, false);
            w.walker.leap();
            let (mut inside, mut under, mut still, mut high) = (0, 0, 0, 0.0f64);
            let mut bounced = 0.0f64;
            for frame in 0..60 * 40 {
                if frame % 150 == 0 {
                    w.view.yaw += 2.4;
                    w.view.pitch = [-0.2, -0.7, 0.1, 0.6][frame / 150 % 4];
                }
                let before = w.walker.rise;
                let up = [0.0, 0.0, 1.0, 0.0, -1.0][frame / 70 % 5];
                w.steer(Vec2::X, frame % 600 >= 300, up);
                if !w.walker.flies {
                    // It came down: up again.
                    w.walker.leap();
                    w.walker.leap();
                } else {
                    bounced = bounced.max((w.walker.rise - before).abs());
                }
                let now = w.walker.pos();
                let place = w.walker.place.as_ref().unwrap();
                inside += place.is_inside(now + DVec3::Z * 1.0) as u32;
                let ground = w.walker.ground(&w.world, now.truncate()).0;
                under += (now.z < ground - 0.05) as u32;
                still += (w.walker.speed < 0.5) as u32;
                high = high.max(now.z - ground);
            }
            println!(
                "{name}: inside {inside}, under the ground {under}, still {still}, up to {high:.0} m high, \
                 speed up or down changes by {bounced:.1} m/s at once"
            );
            assert_eq!((inside, under), (0, 0), "{name}");
            // Where it is let fall it comes to its feet again, unless that is in the sea.
            for _ in 0..200 {
                w.steer(Vec2::ZERO, false, 1.0);
            }
            if !w.walker.drop(&w.world) {
                continue;
            }
            let mut frames = 0;
            let mut fastest = 0.0f64;
            while (w.walker.in_air || w.walker.figure.state.sunk > 0.0) && frames < 3_000 {
                w.step(Vec2::ZERO, false);
                fastest = fastest.max(-w.walker.rise);
                frames += 1;
            }
            println!("{name}: fell at up to {fastest:.0} m/s");
            assert!(!w.walker.in_air && fastest > HARD);
            let at = w.walker.pos();
            let mut far = 0.0f64;
            for _ in 0..4 {
                w.view.yaw += 1.6;
                (0..90).for_each(|_| w.step(Vec2::X, false));
                far = far.max(w.walker.pos().distance(at));
            }
            assert!(far > 0.5, "{name}: stuck");
        }
    }

    /// Up real stairs and down again, at a walk and at a run.
    #[test]
    fn climbs_stairs() {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        // Where they begin, the way up and how far that is.
        const STAIRS: [(&str, f64, f64, f32, f64); 3] = [
            ("Vedenar", 3_303_595.13, 1_096_192.81, -FRAC_PI_2, 4.4),
            ("Vedenar", 3_303_353.54, 1_096_332.48, PI, 3.7),
            ("Kharbranth", 3_083_660.0, 839_791.0, FRAC_PI_4, 3.2),
        ];
        for (name, x, y, yaw, up) in STAIRS {
            for runs in [false, true] {
                let Some(mut w) = Walk::start(DVec2::new(x, y), false, yaw) else {
                    return;
                };
                let start = w.walker.pos();
                let mut top = start;
                let mut hop = 0.0f64;
                let mut frames = 0;
                while top.truncate().distance(start.truncate()) < 7.8 && frames < 900 {
                    w.view.yaw = yaw;
                    let before = w.walker.level;
                    w.step(Vec2::X, runs);
                    hop = hop.max((w.walker.level - before).abs());
                    top = w.walker.pos();
                    frames += 1;
                }
                let high = top.z - start.z;
                for _ in 0..if runs { 180 } else { 420 } {
                    w.step(Vec2::NEG_X, runs);
                }
                let down = w.walker.pos().z - top.z;
                println!(
                    "{name}: {high:.2} m up in {:.1} s, camera at most {hop:.3} m a frame, {down:.2} m down",
                    frames as f64 * DT
                );
                assert!(
                    high > up && down < -up * 0.8,
                    "{name}: {high} up, {down} down"
                );
            }
        }
    }

    #[test]
    fn surroundings_are_there_quickly() {
        let Some(mut w) = Walk::start(DVec2::new(4_107_632.0, 1_700_768.0), false, 0.0) else {
            return;
        };
        let place = w.walker.place.clone().unwrap();
        let t = Instant::now();
        for _ in 0..600 {
            w.step(Vec2::X, false);
        }
        println!(
            "{} triangles, a step takes {:?}",
            place.triangles(),
            t.elapsed() / 600
        );
    }
}
