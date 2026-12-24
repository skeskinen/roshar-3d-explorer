//! Townsfolk near the camera, who stroll between the houses that are loaded there.
//!
//! Where one can walk is worked out in chunks by background threads, from the ground and the solids that stand on it.
//! Nobody is outdoors in a highstorm, and few are at night.

use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc,
    mpsc::{Receiver, Sender, channel},
};

use glam::{DVec2, DVec3, Quat, Vec2, Vec3};
use rayon::prelude::*;
use roshar_figure::{Act, BLOW, Look, MEET, State, Wish};
use roshar_pack::{Doing, Material, Scene, Shape, WorldPack};

use crate::{
    Weather,
    figures::{Figure, Folk, Ground, Kind, chance},
    footways::Footways,
    herd::{Herd, Pen},
    objects::{ObjectManager, ReadyCell},
    traffic::Traffic,
};

/// Side of a chunk, in metres and in cells.
const SIDE: i32 = 64;
/// Chunks are laid out with this much around them, so that houses beyond their edge count.
const PAD: i32 = 24;
/// People are about within this distance.
const RADIUS: f64 = 230.0;
/// In a scene, where they are fewer and stay in their places.
const SCENE_M: f64 = 900.0;
/// No farther from a house than this.
const HOME_M: f32 = 22.0;
/// Free ground for each of them, square metres.
const ROOM: usize = 48;
const MOST_IN_CHUNK: usize = 32;
/// For each house of the chunk.
const HOUSEHOLD: usize = 3;
/// For each stall of a market.
const CUSTOMERS: usize = 4;

type Key = (i32, i32);

/// How many cells it is from each cell to the nearest obstacle, up to 3. 0 where nobody goes.
struct Chunk {
    free: Vec<u8>,
    /// Where people are when it is first seen.
    starts: Vec<Start>,
    /// The colour of the soldiers who live there.
    camp: Option<[f32; 3]>,
    /// Places before the stalls of a market, and which way the wares are.
    stands: Vec<(DVec2, f32)>,
    /// Those whose middle is in it.
    pens: Vec<Pen>,
    /// What there is to walk on above the ground, and the height of the way in each cell.
    raised: Option<(Footways, Vec<f32>)>,
}

/// Someone's place at first.
#[derive(Clone, Copy)]
struct Start {
    at: DVec2,
    role: Role,
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Strolls,
    /// Before wares in this direction.
    Buys(f32),
    /// To someone who stands there, for so many seconds.
    Talks(DVec2, f32),
    /// With a spear, in a squad that looks this way.
    Drills(f32),
    /// Before the squad.
    Commands(f32),
    /// Against someone in this direction, as the first of the two or not, and the clock of both.
    Fights(f32, bool, f64),
    /// Looking this way, on something of this height.
    Sits(f32, f32),
}

/// So far from the middle of a cart's way one is safe.
const CART_M: f32 = 1.35;

struct Person {
    figure: Figure,
    goal: DVec2,
    /// Where to look on arrival, at a stall, and since then.
    face: Option<f32>,
    watch: Option<f32>,
    /// Someone to talk to.
    talk: Option<DVec2>,
    /// Seconds until it has something to say again.
    said: f32,
    /// Drills or commands, for good.
    drills: Option<(f32, Act)>,
    /// To and fro, metres a second.
    sways: f32,
    /// What it carries about.
    load: Act,
    /// Seconds to stand still.
    wait: f32,
    pace: f32,
    /// Counts decisions, for the next chance.
    turn: u32,
}

pub(crate) struct Crowd {
    /// When and where shafts met lately.
    blows: Vec<(f32, DVec3)>,
    /// `None` for one without people.
    chunks: HashMap<Key, Option<Chunk>>,
    asked: HashSet<Key>,
    done: (Sender<Built>, Receiver<Built>),
    people: Vec<Person>,
    traffic: Traffic,
    herds: Vec<Herd>,
    /// Which world the chunks are of.
    age: u32,
    time: Option<f32>,
    /// Whether the people of the scene that is on are there.
    staged: bool,
    pub figures: Vec<Figure>,
    /// Where someone is who does not belong to it.
    pub guest: Option<DVec2>,
}

struct Built {
    age: u32,
    key: Key,
    chunk: Option<Chunk>,
}

/// A solid in the way: its place in the world and its size.
pub(crate) struct Block {
    pub pos: Vec3,
    pub rot: Quat,
    pub half: Vec3,
    pub shape: Shape,
    pub material: Material,
}

impl Block {
    /// The roof over a stall.
    pub fn is_stall(&self) -> bool {
        // Awnings in the warcamps are sloping boards.
        let roof = matches!(self.shape, Shape::GableRoof | Shape::HipRoof)
            || (self.shape == Shape::Box && self.half.z < 0.06);
        let (long, wide) = (self.half.x, self.half.y);
        roof && self.material == Material::Canvas && (1.4..4.0).contains(&long) && wide > 1.4
    }

    fn is_bench(&self) -> bool {
        let (long, wide, thick) = (self.half.x, self.half.y, self.half.z);
        self.shape == Shape::Box
            && self.material == Material::Timber
            && (0.7..2.0).contains(&long)
            && (0.12..0.3).contains(&wide)
            && thick < 0.1
    }

    /// The pen beside a shepherd's hut, by its long wall in the south.
    fn pen(&self) -> Option<Pen> {
        let wall = self.shape == Shape::Box
            && self.material == Material::FieldStone
            && (self.half.truncate() - Vec2::new(7.2, 0.55)).length() < 0.01;
        wall.then(|| Pen {
            mid: self.pos.truncate().as_dvec2() + DVec2::Y * 5.6,
            yaw: 0.0,
            half: Vec2::new(6.4, 5.0),
            most: 2,
            size: 0.8,
        })
    }

    pub fn is_house(&self) -> bool {
        use Material::*;
        let flat = self.half.x.min(self.half.y);
        // Eaves of leaves around a hut.
        let hut = self.shape == Shape::Cylinder && self.material == StormRoof && self.half.x > 4.0;
        // Houses in the Purelake are low.
        let clay = self.shape == Shape::Cylinder && self.material == OchrePlaster && flat > 1.9;
        hut || clay
            || flat > 1.3
                && self.half.x.max(self.half.y) < 60.0
                && self.half.z > 1.1
                && matches!(
                    self.shape,
                    Shape::Box
                        | Shape::GableHouse
                        | Shape::StormWedge
                        | Shape::Cylinder
                        | Shape::Dome
                )
                && matches!(
                    self.material,
                    CremStone
                        | DarkAshlar
                        | PaleLimestone
                        | Timber
                        | Canvas
                        | OchrePlaster
                        | Facade
                        | Lattice
                )
    }
}

fn build(world: &WorldPack, key: Key, cells: &[Arc<ReadyCell>]) -> Option<Chunk> {
    const N: i32 = SIDE + 2 * PAD;
    let origin = DVec2::new(key.0 as f64, key.1 as f64) * SIDE as f64;
    let low = origin - PAD as f64;
    let mid = low + N as f64 * 0.5;
    if deserted(world, mid) {
        return None;
    }
    // In the chunk's own frame, heights as in the world.
    let blocks: Vec<Block> = (cells.iter())
        .flat_map(|c| {
            let at = (c.origin - low).as_vec2();
            c.solids.iter().filter_map(move |s| {
                let from = at + s.block_pos().truncate() - N as f32 * 0.5;
                let near = from.abs().max_element() < N as f32 * 0.5 + s.radius;
                near.then(|| {
                    let mut b = s.block();
                    b.pos += at.extend(0.0);
                    b
                })
            })
        })
        .collect();
    let home = |b: &Block| b.is_house() || b.is_stall() || b.pen().is_some();
    if !blocks.iter().any(home) {
        return None;
    }

    // Height at every other metre; not a number in deep water.
    const H: i32 = N / 2 + 1;
    let heights: Vec<f32> = (0..H * H)
        .map(|i| {
            let p = low + DVec2::new((i % H) as f64, (i / H) as f64) * 2.0;
            roshar_gen::walkable(world, p).unwrap_or(f32::NAN)
        })
        .collect();
    let ground = |x: i32, y: i32| {
        let (i, j) = (x / 2, y / 2);
        let [a, b, c, d] = [(0, 0), (1, 0), (0, 1), (1, 1)]
            .map(|(k, l)| heights[((i + k) + H * (j + l)) as usize]);
        let (s, t) = ((x % 2) as f32 * 0.5 + 0.25, (y % 2) as f32 * 0.5 + 0.25);
        let slope = ((b - a).abs().max((d - c).abs())).max((c - a).abs().max((d - b).abs())) / 2.0;
        let z = (a + (b - a) * s) * (1.0 - t) + (c + (d - c) * s) * t;
        (z, slope)
    };
    let index = |x: i32, y: i32| (x + N * y) as usize;
    let mut open = vec![false; (N * N) as usize];
    let mut z = vec![0.0f32; (N * N) as usize];
    let mut home = vec![false; (N * N) as usize];
    for y in 0..N {
        for x in 0..N {
            let (h, slope) = ground(x, y);
            z[index(x, y)] = h;
            open[index(x, y)] = h.is_finite() && slope < 0.45;
        }
    }
    let mut pens: Vec<Pen> = (blocks.iter().filter_map(Block::pen))
        .map(|p| Pen {
            mid: low + p.mid,
            ..p
        })
        .collect();
    for (mid, yaw, half) in world.warcamps.iter().flat_map(roshar_gen::pens) {
        // Some have no room for their fence.
        let corner = (mid - low).as_vec2() + Vec2::from_angle(yaw).rotate(half);
        let post =
            |b: &Block| b.material == Material::Timber && b.pos.truncate().distance(corner) < 0.1;
        if blocks.iter().any(post) {
            pens.push(Pen {
                mid,
                yaw,
                half: half - 0.2,
                most: 7,
                size: 1.0,
            });
        }
    }
    // Nobody walks among the beasts.
    for i in 0..N * N {
        let p = low + DVec2::new((i % N) as f64 + 0.5, (i / N) as f64 + 0.5);
        if pens.iter().any(|pen| pen.holds(p, -0.3)) {
            open[i as usize] = false;
        }
    }
    pens.retain(|p| key_of(p.mid) == key);
    for b in &blocks {
        if matches!(b.shape, Shape::Arch | Shape::Overhang) {
            continue;
        }
        let house = b.is_house() || b.is_stall() || b.pen().is_some();
        let near = if house { HOME_M } else { 0.4 };
        let reach = b.half.length() + near;
        let from = ((b.pos.truncate() - reach).floor().as_ivec2())
            .clamp(glam::IVec2::ZERO, glam::IVec2::splat(N));
        let to = ((b.pos.truncate() + reach).ceil().as_ivec2())
            .clamp(glam::IVec2::ZERO, glam::IVec2::splat(N));
        let back = b.rot.inverse();
        for y in from.y..to.y {
            for x in from.x..to.x {
                let i = index(x, y);
                if !open[i] && home[i] {
                    continue;
                }
                // At the ankle, the hip and the head.
                for up in [0.22, 0.9, 1.7] {
                    let p = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z[i] + up);
                    let out = (back * (p - b.pos)).abs() - b.half;
                    if out.max_element() < 0.4 {
                        open[i] = false;
                    }
                    home[i] |= house && out.max(Vec3::ZERO).length() < HOME_M;
                }
            }
        }
    }

    // Up the stairs and over the bridges.
    let ways = Footways::new(&blocks, N);
    let raised = ways.and_then(|ways| {
        let earth = |p: Vec2| {
            let q = (p * 0.5).clamp(Vec2::ZERO, Vec2::splat((H - 1) as f32 - 0.001));
            let (i, t) = (q.floor().as_ivec2(), q.fract());
            let at = |k: i32, l: i32| heights[((i.x + k) + H * (i.y + l)) as usize];
            let south = at(0, 0) + (at(1, 0) - at(0, 0)) * t.x;
            south + (at(0, 1) + (at(1, 1) - at(0, 1)) * t.x - south) * t.y
        };
        let up = ways.open(&blocks, &mut open, &mut z, earth);
        for i in (0..N * N).filter(|i| up[*i as usize]) {
            let p = Vec2::new((i % N) as f32, (i / N) as f32) + 0.5;
            home[i as usize] = blocks
                .iter()
                .filter(|b| b.is_house())
                .any(|b| b.pos.truncate().distance(p) < b.half.truncate().max_element() + HOME_M);
        }
        up.contains(&true).then(|| (ways, z.clone()))
    });

    let mut free: Vec<u8> = open.iter().map(|o| *o as u8 * 3).collect();
    for far in 1..3u8 {
        let before = free.clone();
        for y in 0..N {
            for x in 0..N {
                let i = index(x, y);
                if before[i] <= far {
                    continue;
                }
                let least = (-1..=1).flat_map(|k| (-1..=1).map(move |l| (x + k, y + l)));
                let least = least
                    .filter(|(k, l)| (0..N).contains(k) && (0..N).contains(l))
                    .map(|(k, l)| before[index(k, l)])
                    .min()
                    .unwrap();
                if least < far {
                    free[i] = far;
                }
            }
        }
    }
    let free: Vec<u8> = (0..SIDE * SIDE)
        .map(|i| {
            let i = index(i % SIDE + PAD, i / SIDE + PAD);
            if home[i] { free[i] } else { 0 }
        })
        .collect();

    let roomy: Vec<i32> = (0..SIDE * SIDE)
        .filter(|i| free[*i as usize] >= 2)
        .collect();
    let inside = |b: &&Block| {
        let p = b.pos.truncate() - PAD as f32;
        p.min_element() >= 0.0 && p.max_element() < SIDE as f32
    };
    let within = || blocks.iter().filter(inside);
    let houses = within().filter(|b| b.is_house()).count();
    let stalls: Vec<&Block> = within().filter(|b| b.is_stall()).collect();
    let count = (roomy.len() / ROOM)
        .min(1 + houses * HOUSEHOLD + stalls.len() * CUSTOMERS)
        .min(MOST_IN_CHUNK);
    let mut stands = Vec::new();
    for b in stalls {
        for (side, along) in (0..14).map(|k| ([-1.0, 1.0][k % 2], (k / 2) as f32 - 3.0)) {
            let (x, y) = (along * 0.9, side * (b.half.y + 0.35));
            if x.abs() > b.half.x {
                continue;
            }
            let p = (b.pos + b.rot * Vec3::new(x, y, 0.0)).truncate() - PAD as f32;
            let (k, l) = (p.x.floor() as i32, p.y.floor() as i32);
            if (0..SIDE).contains(&k) && (0..SIDE).contains(&l) && free[(k + SIDE * l) as usize] > 0
            {
                let way = (b.rot * Vec3::Y * -side).truncate().to_angle();
                stands.push((origin + p.as_dvec2(), way));
            }
        }
    }
    let seed = seed_of(key);
    let spot = |k: u32| {
        let i = roomy[(chance(seed, k) * roomy.len() as f32) as usize];
        origin + DVec2::new((i % SIDE) as f64 + 0.5, (i / SIDE) as f64 + 0.5)
    };
    let room_at = |p: DVec2| {
        let q = (p - origin).floor().as_ivec2();
        let inside = q.min_element() >= 0 && q.max_element() < SIDE;
        inside && free[(q.x + SIDE * q.y) as usize] >= 2
    };
    let mut starts: Vec<Start> = Vec::new();
    let camp = (world.warcamps.iter())
        .find(|c| c.center.distance(mid) < c.radius_m as f64)
        .map(|c| c.tint);
    if camp.is_some() && !roomy.is_empty() {
        let grounds = world.warcamps.iter().flat_map(roshar_gen::drill_lanes);
        for (at, yaw) in grounds.filter(|(at, _)| key_of(*at) == key) {
            // Some rest.
            let lot = seed_of(key_of(at * 7.0));
            if chance(lot, 2) < 0.75 {
                starts.extend(squad(at, yaw).into_iter().filter(|s| {
                    let q = (s.at - low).floor().as_ivec2();
                    let there = q.min_element() >= 0 && q.max_element() < N;
                    there && open[index(q.x, q.y)]
                }));
            }
        }
    }
    let clear = |starts: &[Start], p: DVec2| starts.iter().all(|s| s.at.distance(p) > 1.5);
    // On benches, towards the middle of what they stand around.
    let benches: Vec<&Block> = blocks.iter().filter(|b| b.is_bench()).collect();
    for b in benches.iter().copied().filter(inside) {
        let c = b.pos.truncate();
        let ground = z[index(c.x as i32, c.y as i32)];
        let seat = b.pos.z + b.half.z - ground;
        let other = (benches.iter())
            .map(|o| o.pos.truncate() - c)
            .filter(|d| (0.5..8.0).contains(&d.length()))
            .min_by(|a, b| a.length().total_cmp(&b.length()));
        let (along, out) = (b.rot * Vec3::X, (b.rot * Vec3::Y).truncate());
        let out = out * out.dot(other.unwrap_or(out)).signum();
        if !(0.3..0.6).contains(&seat) {
            continue;
        }
        for (k, x) in [-0.8f32, 0.0, 0.8].into_iter().enumerate() {
            let p = c + along.truncate() * x + out * 0.34;
            let at = low + p.as_dvec2();
            let lot = seed_of(key_of(at * 9.0)) ^ k as u32;
            if x.abs() < b.half.x && chance(lot, 3) < 0.55 {
                starts.push(Start {
                    at,
                    role: Role::Sits(out.to_angle(), seat),
                });
            }
        }
    }
    // Soldiers at rest sit together.
    for k in 0..if camp.is_some() && !roomy.is_empty() {
        3
    } else {
        0
    } {
        let (mid, many) = (spot(k + 2_000), 3 + (chance(seed, k + 2_100) * 3.0) as u32);
        let ring: Vec<Start> = (0..many)
            .map(|i| {
                let turn = (i as f32 + 0.3 * chance(seed, k * 9 + i + 2_200)) / many as f32;
                let way = DVec2::from_angle((turn * std::f32::consts::TAU) as f64);
                Start {
                    at: mid + way * (0.75 + 0.12 * many as f64),
                    role: Role::Sits((-way).to_angle() as f32, 0.0),
                }
            })
            .collect();
        if ring.iter().all(|s| room_at(s.at) && clear(&starts, s.at)) {
            starts.extend(ring);
        }
    }
    // And townsfolk with their backs to a wall.
    let by_wall: Vec<i32> = (0..SIDE * SIDE)
        .filter(|i| free[*i as usize] == 1)
        .collect();
    for k in 0..(count / 7) as u32 {
        if by_wall.is_empty() {
            break;
        }
        let i = by_wall[(chance(seed, k + 2_300) * by_wall.len() as f32) as usize];
        let (x, y) = (i % SIDE, i / SIDE);
        let mut away = Vec2::ZERO;
        for (dx, dy) in (-2..=2).flat_map(|a| (-2..=2).map(move |b| (a, b))) {
            let (a, b) = (x + dx, y + dy);
            let inside = (0..SIDE).contains(&a) && (0..SIDE).contains(&b);
            if inside && free[(a + SIDE * b) as usize] == 0 {
                away -= Vec2::new(dx as f32, dy as f32);
            }
        }
        let at = origin + DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
        if away.length() > 5.0
            && clear(&starts, at)
            && stands.iter().all(|s| s.0.distance(at) > 2.5)
        {
            starts.push(Start {
                at,
                role: Role::Sits(away.to_angle(), 0.0),
            });
        }
    }
    let mut k = 0;
    while !roomy.is_empty() && starts.len() < count {
        k += 1;
        if chance(seed, k + 500) < 0.6 && !stands.is_empty() {
            let (at, way) = stands[(chance(seed, k + 700) * stands.len() as f32) as usize];
            if starts.iter().all(|s| s.at.distance(at) > 0.8) {
                starts.push(Start {
                    at,
                    role: Role::Buys(way),
                });
                continue;
            }
        }
        let at = spot(k);
        let way = DVec2::from_angle((chance(seed, k + 1_100) * std::f32::consts::TAU) as f64);
        let other = at + way * (0.95 + 0.3 * chance(seed, k + 1_200)) as f64;
        let apart = |p: DVec2| starts.iter().all(|s| s.at.distance(p) > 1.5);
        if chance(seed, k + 1_300) < 0.28 && room_at(other) && apart(at) && apart(other) {
            let long = 10.0 + 60.0 * chance(seed, k + 1_400);
            starts.push(Start {
                at,
                role: Role::Talks(other, long),
            });
            starts.push(Start {
                at: other,
                role: Role::Talks(at, long),
            });
        } else {
            starts.push(Start {
                at,
                role: Role::Strolls,
            });
        }
    }
    (!roomy.is_empty() || !pens.is_empty()).then_some(Chunk {
        free,
        starts,
        camp,
        stands,
        pens,
        raised,
    })
}

/// The people of a scene, where there is room for them.
fn staged(world: &WorldPack, scene: &Scene) -> Vec<Person> {
    let centre = scene.center();
    let folk = folk_at(world, centre);
    let clear = |p: Vec2| {
        let free = scene.place.solids.iter().all(|s| {
            let from = p - s.pos.truncate();
            if from.length() > s.half.length() + 0.5 {
                return true;
            }
            [0.3, 1.0, 1.7].iter().all(|up| {
                let q = s.rot.inverse() * (from.extend(*up - s.pos.z));
                (q.abs() - s.half).max_element() > 0.35
            })
        });
        free && roshar_gen::dry_ground(world, centre + p.as_dvec2()).is_some()
    };
    let mut people = Vec::new();
    for (n, group) in scene.people.iter().enumerate() {
        let seed = scene.place.name.len() as u32 * 7_907 + n as u32 * 104_729;
        let reach = group.area.shape.reach_m();
        let ahead = Vec2::from_angle(group.facing);
        // Places, and what one does there.
        let mut starts: Vec<(Vec2, Role, bool)> = Vec::new();
        let free = |p: Vec2| group.area.distance(p) <= 0.0 && clear(p);
        let some = |k: u32| {
            let at = Vec2::new(chance(seed, k * 2), chance(seed, k * 2 + 1)) * 2.0 - 1.0;
            group.area.center + at * reach
        };
        let count = group.count as usize;
        match group.doing {
            Doing::Ranks => {
                let (across, deep) = (1.15, 1.5);
                let (n, m) = ((reach / across) as i32, (reach / deep) as i32);
                // From the first rank back.
                for (i, j) in (-m..=m).flat_map(|i| (-n..=n).map(move |j| (i, j))) {
                    let k = ((i + m) * (2 * n + 1) + j + n) as u32;
                    let off = Vec2::new(chance(seed, k * 3), chance(seed, k * 3 + 1)) - 0.5;
                    let p = group.area.center - ahead * (i as f32 * deep)
                        + ahead.perp() * (j as f32 * across)
                        + off * 0.16;
                    if starts.len() < count && free(p) {
                        let turn = 0.12 * (chance(seed, k * 3 + 2) - 0.5);
                        starts.push((p, Role::Commands(group.facing + turn), false));
                    }
                }
            }
            Doing::Stand | Doing::Fight => {
                let fight = group.doing == Doing::Fight;
                let apart = if fight { 2.2 } else { 1.0 };
                for k in 0..count as u32 * 12 {
                    if starts.len() + 1 >= count {
                        break;
                    }
                    let p = some(k + 10);
                    let turn = chance(seed, k + 90_000) - 0.5;
                    let way = if fight {
                        Vec2::from_angle(group.facing + turn * 0.9)
                    } else {
                        Vec2::from_angle(turn * std::f32::consts::TAU)
                    };
                    let q = p + way
                        * apart
                        * (1.0 + if fight { 0.0 } else { 0.3 } * chance(seed, k + 95_000));
                    let room = |p: Vec2| {
                        free(p) && starts.iter().all(|s| s.0.distance(p) > 1.3 + 0.6 * apart)
                    };
                    if !room(p) || !room(q) {
                        continue;
                    }
                    let (a, b) = ((q - p).to_angle(), (p - q).to_angle());
                    if fight {
                        let clock = 500.0 * chance(seed, k + 98_000) as f64;
                        starts.push((p, Role::Fights(a, true, clock), false));
                        starts.push((q, Role::Fights(b, false, clock), true));
                    } else if chance(seed, k + 97_000) < 0.6 {
                        let world_of = |p: Vec2| centre + p.as_dvec2();
                        starts.push((p, Role::Talks(world_of(q), f32::MAX), false));
                        starts.push((q, Role::Talks(world_of(p), f32::MAX), false));
                    } else {
                        starts.push((p, Role::Commands(a), false));
                    }
                }
            }
        }
        people.extend(starts.into_iter().enumerate().map(|(k, (p, role, other))| {
            let tint = if other { group.against } else { group.tint };
            let start = Start {
                at: centre + p.as_dvec2(),
                role,
            };
            let seed = seed.wrapping_add(k as u32 * 7_919);
            Person::staged(seed, folk, group.soldiers, tint, start)
        }));
    }
    people
}

/// Three ranks of four with their officer before them, around `at`.
fn squad(at: DVec2, yaw: f32) -> Vec<Start> {
    let ahead = DVec2::from_angle(yaw as f64);
    let place = |x: f64, y: f64| at + ahead * x + ahead.perp() * y;
    let mut all = vec![Start {
        at: place(7.4, 0.0),
        role: Role::Commands(yaw + std::f32::consts::PI),
    }];
    for rank in 0..3 {
        for file in 0..4 {
            // There and back, so that neighbours come one after the other.
            let y = if rank % 2 == 0 { file } else { 3 - file } as f64;
            all.push(Start {
                at: place(3.4 - 3.4 * rank as f64, (y - 1.5) * 1.9),
                role: Role::Drills(yaw),
            });
        }
    }
    all
}

fn seed_of(key: Key) -> u32 {
    (key.0 as u32).wrapping_mul(0x9E37_79B9) ^ (key.1 as u32).wrapping_mul(0x85EB_CA6B)
}

/// Who lives there, after the land it is in.
pub(crate) fn folk_at(world: &WorldPack, p: DVec2) -> Folk {
    match world.sample_macro_height_and_nation(p).1 {
        11 | 12 | 14..=16 => Folk::West,
        17 | 21 => Folk::Shin,
        18..=20 => Folk::North,
        _ => Folk::East,
    }
}

/// Places with houses but without people.
pub(crate) fn deserted(world: &WorldPack, p: DVec2) -> bool {
    let by = |name: &str, far: f64| {
        let s = world.settlements.iter().find(|s| s.name.starts_with(name));
        s.is_some_and(|s| s.pos.distance(p) < far)
    };
    by("Akinah", 20_000.0)
        || (by("Rathalas", 2_500.0) && !world.era_shown().stands("Rathalas (The Rift)"))
}

fn key_of(p: DVec2) -> Key {
    let k = (p / SIDE as f64).floor();
    (k.x as i32, k.y as i32)
}

type Chunks = HashMap<Key, Option<Chunk>>;

fn free_at(chunks: &Chunks, p: DVec2) -> u8 {
    let key = key_of(p);
    let Some(Some(chunk)) = chunks.get(&key) else {
        return 0;
    };
    let q = (p - DVec2::new(key.0 as f64, key.1 as f64) * SIDE as f64).as_ivec2();
    chunk.free[(q.x.clamp(0, SIDE - 1) + SIDE * q.y.clamp(0, SIDE - 1)) as usize]
}

/// The height of a way above the ground, where there is one.
fn raised_at(chunks: &Chunks, p: DVec2) -> Option<f32> {
    let key = key_of(p);
    let (ways, heights) = chunks.get(&key)?.as_ref()?.raised.as_ref()?;
    let q = p - DVec2::new(key.0 as f64, key.1 as f64) * SIDE as f64 + PAD as f64;
    let cell = q.as_ivec2();
    let z = heights[(cell.x + (SIDE + 2 * PAD) * cell.y) as usize];
    // Stairs rise by up to 45 cm from the middle of a cell to its corner.
    ways.top_near(q.as_vec2(), z, 0.6)
}

/// The least room on the straight way between two places.
fn room_between(chunks: &Chunks, a: DVec2, b: DVec2) -> u8 {
    let steps = (a.distance(b) / 0.5).ceil().max(1.0) as i32;
    (1..=steps)
        .map(|k| free_at(chunks, a.lerp(b, k as f64 / steps as f64)))
        .min()
        .unwrap_or(0)
}

impl Person {
    fn staged(seed: u32, folk: Folk, soldier: bool, tint: Option<Vec3>, start: Start) -> Self {
        let mut one = Self::new(seed, folk, None, start);
        let mut state = one.figure.state;
        let mut act = std::mem::take(&mut state.act);
        if soldier && one.figure.kind != Kind::Guard {
            one.figure = Figure::new(Kind::Guard, folk, state);
            if chance(seed, 48) < 0.6 {
                act = Act::Post;
            }
        } else if !soldier && one.figure.kind == Kind::Guard {
            one.figure = Figure::anyone(folk, state);
            act = Act::Nothing;
        }
        one.figure = one.figure.doing(act);
        one.load = if one.drills.is_some() {
            Act::Nothing
        } else {
            act
        };
        if let Some((_, what)) = &mut one.drills {
            *what = act;
        }
        if let (Some(tint), true) = (tint, soldier) {
            one.figure.wear(tint);
        }
        one
    }

    fn new(seed: u32, folk: Folk, camp: Option<[f32; 3]>, start: Start) -> Self {
        let pos = start.at;
        let mut watch = None;
        let mut talk = None;
        let mut drills = None;
        let mut sways = 0.0;
        let mut wait = if chance(seed, 43) < 0.2 {
            1.0 + 20.0 * chance(seed, 44)
        } else {
            0.0
        };
        let mut yaw = chance(seed, 41) * std::f32::consts::TAU;
        match start.role {
            Role::Strolls => {}
            Role::Buys(way) => {
                (yaw, watch) = (way, Some(way));
                wait = 1.0 + 20.0 * chance(seed, 44);
            }
            Role::Talks(other, long) => {
                yaw = (other - pos).as_vec2().to_angle();
                (talk, wait) = (Some(other), long);
            }
            Role::Drills(way) => (yaw, drills) = (way, Some((way, Act::Drill))),
            Role::Sits(way, _) => (yaw, drills) = (way, Some((way, Act::Sit))),
            Role::Commands(way) => (yaw, drills) = (way, Some((way, Act::Post))),
            Role::Fights(way, first, _) => {
                (yaw, drills) = (way, Some((way, Act::Duel(first))));
                sways = if first { 0.45 } else { -0.45 };
            }
        }
        if drills.is_some() {
            wait = f32::MAX;
        }
        let pace = 0.95 + 0.5 * chance(seed, 42);
        let state = if wait > 0.0 {
            State::standing(pos, yaw, seed)
        } else {
            State::going(pos, yaw, pace, chance(seed, 45) as f64, seed)
        };
        let soldier = camp.is_some() && chance(seed, 47) < 0.75;
        let seat = match start.role {
            Role::Sits(_, seat) => Some(seat),
            _ => None,
        };
        let sits = seat.is_some();
        let mut figure = if (drills.is_some() && !sits) || soldier {
            Figure::new(Kind::Guard, folk, state)
        } else {
            Figure::anyone(folk, state)
        };
        if let (Kind::Guard, Some(tint)) = (figure.kind, camp) {
            figure.wear(tint.into());
        }
        let adult = figure.body.scale() > 0.8;
        let load = match (figure.kind, chance(seed, 48)) {
            _ if drills.is_some() || !adult => Act::Nothing,
            (Kind::Guard, x) if x < 0.6 => Act::Post,
            (Kind::Guard, _) => Act::Nothing,
            (_, x) if x < 0.10 => Act::Basket,
            (Kind::Townsman, x) if x < 0.22 => Act::Sack,
            _ => Act::Nothing,
        };
        let act = drills.map_or(load, |d| d.1);
        figure = figure.doing(act);
        if let Some(seat) = seat {
            (figure.state.sat, figure.state.seat) = (1.0, seat);
        }
        match start.role {
            // All at once.
            Role::Drills(_) => figure.state.clock = 0.0,
            Role::Fights(_, _, clock) => figure.state.clock = clock,
            _ => {}
        }
        Self {
            figure,
            goal: pos,
            face: None,
            watch,
            talk,
            said: 20.0 * chance(seed, 49),
            drills,
            sways,
            load,
            wait,
            pace,
            turn: 0,
        }
    }

    /// On the floor that is there, if any; a step up or down takes a moment.
    fn stand(&mut self, chunks: &Chunks, ground: &impl Fn(DVec2) -> f32, dt: f32) {
        let pos = self.figure.state.pos;
        let floor = raised_at(chunks, pos);
        self.figure.floor = match (self.figure.floor, floor) {
            (None, None) => None,
            (None, Some(z)) if dt == 0.0 => Some(z),
            (before, _) => {
                let earth = ground(pos);
                let (from, to) = (before.unwrap_or(earth), floor.unwrap_or(earth).max(earth));
                let z = from + (to - from) * (1.0 - (-9.0 * dt).exp());
                (floor.is_some() || (z - earth).abs() > 0.02).then_some(z)
            }
        };
    }

    /// Whether it would stop for a word.
    fn is_free(&self) -> bool {
        self.wait == 0.0 && self.face.is_none() && self.said == 0.0 && self.turn > 0
    }

    fn chance(&mut self) -> f32 {
        self.turn += 1;
        chance(self.figure.state.seed, 1_000 + self.turn)
    }

    /// Somewhere to walk to in a straight line, rather onwards than back.
    fn choose(&mut self, chunks: &Chunks, others: &Others) -> bool {
        let (pos, yaw) = (self.figure.state.pos, self.figure.state.yaw);
        (self.face, self.watch, self.talk) = (None, None, None);
        if let Some(Some(chunk)) = chunks.get(&key_of(pos))
            && !chunk.stands.is_empty()
            && self.chance() < 0.6
        {
            // To a stall, if nobody stands there.
            let (to, face) = chunk.stands[(self.chance() * chunk.stands.len() as f32) as usize];
            let mut taken = false;
            others.near(to, |o| taken |= o.pos.distance(to) < 0.8);
            if !taken && to.distance(pos) < 22.0 && room_between(chunks, pos, to) > 0 {
                self.goal = to;
                self.face = Some(face);
                return true;
            }
        }
        let mut best = (0.0, pos);
        for k in 0..12 {
            let turn = (k as f32 + self.chance() - 0.5) * (std::f32::consts::TAU / 12.0);
            let far = 4.0 + 10.0 * self.chance() as f64;
            let to = pos + DVec2::from_angle((yaw + turn) as f64) * far;
            let room = room_between(chunks, pos, to);
            let score = 1.5 + turn.cos() + 0.35 * room as f32 + 0.8 * self.chance();
            if room > 0 && score > best.0 {
                best = (score, to);
            }
        }
        self.goal = best.1;
        best.0 > 0.0
    }

    fn step(&mut self, chunks: &Chunks, others: &Others, ground: &impl Fn(DVec2) -> f32, dt: f32) {
        let (pos, body) = (self.figure.state.pos, self.figure.body);
        if let Some((yaw, act)) = self.drills {
            let t = self.figure.state.clock as f32 * 1.1;
            let sway = t.sin() * 0.6 + (t * 1.7 + 1.0).sin() * 0.4;
            let wish = Wish {
                velocity: Vec2::from_angle(yaw) * (self.sways * sway),
                yaw,
                act,
                ..Wish::default()
            };
            return self.figure.state.advance(&body, &wish, ground, dt);
        }
        if self.is_free() {
            // Two who meet both come to the same decision.
            let me = self.figure.state.seed;
            let mut met = None;
            others.near(pos, |o| {
                let far = o.pos.distance(pos);
                if o.free && o.seed != me && far > 0.7 && far < 1.6 {
                    let both = o.seed.min(me).wrapping_mul(31) ^ o.seed.max(me);
                    if chance(both, 1) < 0.25 {
                        met = Some((o.pos, 6.0 + 24.0 * chance(both, 2)));
                    }
                }
            });
            if let Some((other, long)) = met {
                (self.talk, self.wait, self.goal) = (Some(other), long, pos);
                self.said = long + 25.0;
            }
        }
        self.said = (self.said - dt).max(0.0);
        self.wait = (self.wait - dt).max(0.0);
        let near = if self.face.is_some() { 0.3 } else { 0.8 };
        if self.wait == 0.0 && pos.distance(self.goal) < near {
            if self.face.is_some() {
                self.watch = self.face.take();
                self.wait = 8.0 + 20.0 * self.chance();
            } else if self.turn > 0 && self.chance() < 0.1 {
                self.wait = 3.0 + 10.0 * self.chance();
            } else if !self.choose(chunks, others) {
                self.wait = 2.0;
            }
        }
        // Out of the way of a cart, to the nearer side if one can.
        let mut leave = None;
        others.near(pos, |o| {
            if let Some(way) = o.cart {
                let off = (pos - o.pos).as_vec2();
                let aside = off.dot(way.perp());
                if off.dot(way).abs() < 1.2 && aside.abs() < CART_M {
                    leave = Some(way.perp() * if aside < 0.0 { -1.0 } else { 1.0 });
                }
            }
        });
        if let Some(side) = leave {
            let free = |side: &Vec2| free_at(chunks, pos + side.as_dvec2() * 0.9) > 0;
            if let Some(side) = [side, -side].into_iter().find(free) {
                (self.talk, self.watch, self.face) = (None, None, None);
                (self.wait, self.goal) = (0.0, pos + side.as_dvec2() * 1.2);
                let wish = Wish {
                    velocity: side * 1.2,
                    yaw: side.to_angle(),
                    look: Look::Ahead,
                    act: self.load,
                };
                return self.figure.state.advance(&body, &wish, ground, dt);
            }
        }
        let yaw = self.figure.state.yaw;
        let (yaw, busy) = match (self.talk, self.watch) {
            _ if self.wait == 0.0 => (yaw, Act::Nothing),
            (Some(other), _) => ((other - pos).as_vec2().to_angle(), Act::Talk),
            (_, Some(way)) => (way, Act::Browse),
            _ => (yaw, Act::Nothing),
        };
        let mut wish = Wish {
            velocity: Vec2::ZERO,
            yaw,
            look: match self.talk {
                Some(other) if self.wait > 0.0 => {
                    Look::At(other.extend((ground(other) + 1.55) as f64))
                }
                _ => Look::Ahead,
            },
            act: if self.load == Act::Nothing {
                busy
            } else {
                self.load
            },
        };
        if self.wait == 0.0 {
            let way = (self.goal - pos).as_vec2().normalize_or_zero();
            // Pass others on the right.
            let mut aside = Vec2::ZERO;
            let mut slow = 1.0f32;
            others.near(pos, |other| {
                if other.cart.is_some() {
                    return;
                }
                let to = (other.pos - pos).as_vec2();
                let far = to.length();
                if far > 0.05 && far < 1.6 && to.dot(way) > -0.2 {
                    let near = 1.0 - far / 1.6;
                    aside += (-way.perp() * 1.4 - to / far * 0.8) * near;
                    slow = slow.min(1.0 - 0.6 * near);
                }
            });
            let way = (way + aside).normalize_or(way);
            let ahead = pos + way.as_dvec2() * 0.7;
            if free_at(chunks, ahead) == 0 && free_at(chunks, pos) > 0 {
                // A wall: think again.
                self.goal = pos;
                self.wait = 0.3;
            } else {
                wish.yaw = way.to_angle();
                // Turn before walking on.
                let facing = way.dot(Vec2::from_angle(self.figure.state.yaw)).max(0.0);
                wish.velocity = way * (self.pace * slow * facing);
            }
        }
        self.figure.state.advance(&body, &wish, ground, dt);
    }
}

/// Who is where, by squares of two metres.
struct Others(HashMap<Key, Vec<Other>>);

#[derive(Clone, Copy)]
struct Other {
    pos: DVec2,
    seed: u32,
    /// Would stop for a word.
    free: bool,
    /// Not someone, but a place before a cart that comes this way.
    cart: Option<Vec2>,
}

impl Others {
    fn of(people: &[Person]) -> Self {
        let mut all = Self(HashMap::new());
        for p in people {
            all.add(Other {
                pos: p.figure.state.pos,
                seed: p.figure.state.seed,
                free: p.is_free(),
                cart: None,
            });
        }
        all
    }

    fn add(&mut self, one: Other) {
        self.0.entry(Self::square(one.pos)).or_default().push(one);
    }

    fn square(p: DVec2) -> Key {
        ((p.x / 2.0).floor() as i32, (p.y / 2.0).floor() as i32)
    }

    fn near(&self, p: DVec2, mut say: impl FnMut(Other)) {
        let (x, y) = Self::square(p);
        for key in (-1..=1).flat_map(|k| (-1..=1).map(move |l| (x + k, y + l))) {
            for other in self.0.get(&key).into_iter().flatten() {
                say(*other);
            }
        }
    }
}

impl Crowd {
    /// Where shafts met after the first time and up to the second, as ways from `eye`.
    pub fn blows(&self, eye: DVec3, when: (f32, f32)) -> impl Iterator<Item = Vec3> + '_ {
        (self.blows.iter())
            .filter(move |(t, _)| *t > when.0 && *t <= when.1)
            .map(move |(_, at)| (*at - eye).as_vec3())
            .filter(|way| way.length() < 250.0)
    }

    pub fn new() -> Self {
        Self {
            blows: Vec::new(),
            chunks: HashMap::new(),
            asked: HashSet::new(),
            done: channel(),
            people: Vec::new(),
            traffic: Traffic::default(),
            herds: Vec::new(),
            age: 0,
            time: None,
            staged: false,
            figures: Vec::new(),
            guest: None,
        }
    }

    pub fn set_world(&mut self) {
        self.age += 1;
        self.chunks.clear();
        self.asked.clear();
        self.people.clear();
        self.traffic.clear();
        self.herds.clear();
        self.staged = false;
    }

    /// Move everyone on to `time`. With `settle` all chunks whose houses are there are ready before this returns.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        world: &Arc<WorldPack>,
        objects: &ObjectManager,
        ground: &mut Ground,
        eye: DVec3,
        weather: &Weather,
        time: f32,
        settle: bool,
    ) {
        self.figures.clear();
        let dt = self.time.map_or(0.0, |t| time - t);
        self.time = Some(time);
        (self.blows).retain(|(t, _)| (0.0..1.0).contains(&(time - t)));
        let about = match weather.highstorm {
            s if s > 0.25 => 0.0,
            _ => 1.0 - 0.85 * weather.night,
        };
        let here = eye.truncate();
        let high = eye.z - world.sample_macro_height(here).max(0.0) as f64 > 900.0;
        let dt = dt.min(0.1);
        if let Some(scene) = world.active_scene() {
            // It brings its own people.
            if !self.staged {
                self.people = staged(world, scene);
                self.staged = true;
            }
            if scene.center().distance(here) > scene.place.radius_m as f64 + 600.0 {
                return;
            }
            let cache = std::cell::RefCell::new(ground);
            let ground = |p: DVec2| cache.borrow_mut().at(world, p) as f32;
            let near = |p: &&mut Person| p.figure.state.pos.distance(here) < SCENE_M;
            for p in self.people.iter_mut().filter(near) {
                p.step(&self.chunks, &Others(HashMap::new()), &ground, dt);
                self.figures.push(p.figure);
                let state = &p.figure.state;
                // How many times shafts have met.
                let met = |clock: f64| (clock / BLOW - MEET as f64).floor();
                if state.act == Act::Duel(true) && met(state.clock) != met(state.clock - dt as f64)
                {
                    let at = state.pos + DVec2::from_angle(state.yaw as f64) * 1.1;
                    self.blows.push((time, at.extend(ground(at) as f64 + 1.3)));
                }
            }
            return;
        }
        if about <= 0.0 || high {
            return;
        }
        let far = |key: &Key| {
            let mid = DVec2::new(key.0 as f64 + 0.5, key.1 as f64 + 0.5) * SIDE as f64;
            mid.distance(here)
        };
        self.chunks.retain(|k, _| far(k) < RADIUS + 50.0);
        self.people
            .retain(|p| p.figure.state.pos.distance(here) < RADIUS + 60.0);

        let reach = (RADIUS / SIDE as f64).ceil() as i32;
        let mid = key_of(here);
        let mut wanted: Vec<(Key, Vec<Arc<ReadyCell>>)> = (-reach..=reach)
            .flat_map(|k| (-reach..=reach).map(move |l| (mid.0 + k, mid.1 + l)))
            .filter(|k| far(k) < RADIUS && !self.chunks.contains_key(k) && !self.asked.contains(k))
            .filter_map(|k| {
                let low = DVec2::new(k.0 as f64, k.1 as f64) * SIDE as f64;
                Some((k, objects.cells_over(low, low + SIDE as f64, PAD as f64)?))
            })
            .collect();
        let mut built: Vec<Built> = self.done.1.try_iter().collect();
        if settle {
            let age = self.age;
            built.par_extend(wanted.par_iter().map(|(key, cells)| Built {
                age,
                key: *key,
                chunk: build(world, *key, cells),
            }));
        } else {
            wanted.sort_by(|a, b| far(&a.0).total_cmp(&far(&b.0)));
            wanted.truncate(2usize.saturating_sub(self.asked.len()));
            for (key, cells) in wanted {
                self.asked.insert(key);
                let (world, send, age) = (world.clone(), self.done.0.clone(), self.age);
                let job = move || {
                    let chunk = build(&world, key, &cells);
                    let _ = send.send(Built { age, key, chunk });
                };
                if cfg!(target_arch = "wasm32") {
                    job();
                } else {
                    rayon::spawn(job);
                }
            }
        }
        built.sort_by_key(|b| b.key);
        for Built { age, key, chunk } in built {
            if age != self.age {
                continue;
            }
            self.asked.remove(&key);
            for (k, pen) in chunk.iter().flat_map(|c| c.pens.iter().enumerate()) {
                if self.herds.iter().all(|h| h.pen.mid != pen.mid) {
                    let seed = seed_of(key) ^ (k as u32 + 77);
                    self.herds.push(Herd::new(*pen, seed));
                }
            }
            if let Some(chunk) = &chunk
                && !chunk.starts.is_empty()
            {
                // Some may have walked in from elsewhere.
                let there = |p: &&Person| key_of(p.figure.state.pos) == key;
                let there = self.people.iter().filter(there).count();
                let left = chunk.starts.len().saturating_sub(there);
                let taken: Vec<DVec2> = (self.people.iter())
                    .map(|p| p.figure.state.pos)
                    .filter(|p| p.distance(chunk.starts[0].at) < 2.0 * SIDE as f64)
                    .collect();
                let free =
                    (chunk.starts.iter()).filter(|s| taken.iter().all(|t| t.distance(s.at) > 0.6));
                let seed = seed_of(key);
                let folk = folk_at(world, chunk.starts.first().map_or(here, |s| s.at));
                self.people
                    .extend((free.enumerate().take(left)).map(|(k, start)| {
                        let seed = seed.wrapping_add(k as u32 * 7_919);
                        Person::new(seed, folk, chunk.camp, *start)
                    }));
            }
            self.chunks.insert(key, chunk);
        }

        let cache = std::cell::RefCell::new(ground);
        let ground = |p: DVec2| cache.borrow_mut().at(world, p) as f32;
        if dt > 0.0 {
            let mut others = Others::of(&self.people);
            for (pos, way) in self.traffic.ways() {
                others.add(Other {
                    pos,
                    seed: 0,
                    free: false,
                    cart: Some(way),
                });
            }
            for pos in self.traffic.bodies() {
                others.add(Other {
                    pos,
                    seed: 0,
                    free: false,
                    cart: None,
                });
            }
            if let Some(pos) = self.guest {
                others.add(Other {
                    pos,
                    seed: 0,
                    free: false,
                    cart: None,
                });
            }
            for p in &mut self.people {
                p.step(&self.chunks, &others, &ground, dt);
            }
        }
        for p in &mut self.people {
            p.stand(&self.chunks, &ground, dt);
        }
        let someone = |at: DVec2| {
            let near = |p: &Person| p.figure.state.pos.distance(at) < 1.0;
            self.people.iter().any(near)
        };
        let folk = folk_at(world, here);
        (self.traffic).update(world, here, folk, someone, &ground, dt);
        self.herds
            .retain(|h| h.pen.mid.distance(here) < RADIUS + 60.0);
        for h in &mut self.herds {
            h.update(dt);
            self.figures.extend(h.figures());
        }
        self.figures.extend(self.traffic.figures(about));
        self.figures.extend(
            (self.people.iter())
                .filter(|p| chance(p.figure.state.seed, 46) < about)
                .map(|p| p.figure),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A street grid: walls of 16 m squares with lanes of 5 m between them.
    fn town() -> Chunks {
        let mut chunks = Chunks::new();
        for key in (-1..=1).flat_map(|k| (-1..=1).map(move |l| (k, l))) {
            let room = |v: i32| {
                let v = v.rem_euclid(21);
                if v < 5 {
                    (v + 1).min(5 - v).min(3) as u8
                } else {
                    0
                }
            };
            let free = (0..SIDE * SIDE)
                .map(|i| room(i % SIDE + key.0 * SIDE).max(room(i / SIDE + key.1 * SIDE)))
                .collect();
            chunks.insert(
                key,
                Some(Chunk {
                    free,
                    starts: Vec::new(),
                    camp: None,
                    stands: Vec::new(),
                    pens: Vec::new(),
                    raised: None,
                }),
            );
        }
        chunks
    }

    #[test]
    fn a_crowd_keeps_moving_and_out_of_walls_and_each_other() {
        let chunks = town();
        let mut people: Vec<Person> = (0..60)
            .map(|k| {
                Person::new(
                    k * 7_919,
                    Folk::East,
                    None,
                    Start {
                        at: DVec2::new(2.5 + (k % 3) as f64 * 21.0, k as f64 - 5.0),
                        role: Role::Strolls,
                    },
                )
            })
            .collect();
        let starts: Vec<_> = people.iter().map(|p| p.figure.state.pos).collect();
        let mut far = vec![0.0f64; people.len()];
        let (mut inside, mut close, mut moments) = (0, 0, 0);
        for frame in 0..60 * 60 {
            let others = Others::of(&people);
            for (k, p) in people.iter_mut().enumerate() {
                p.step(&chunks, &others, &|_| 0.0, 1.0 / 60.0);
                far[k] = far[k].max(p.figure.state.pos.distance(starts[k]));
            }
            if frame % 30 == 0 && frame > 300 {
                for (k, p) in people.iter().enumerate() {
                    let pos = p.figure.state.pos;
                    moments += 1;
                    inside += (free_at(&chunks, pos) == 0) as u32;
                    close +=
                        (people[..k].iter()).any(|o| o.figure.state.pos.distance(pos) < 0.3) as u32;
                }
            }
        }
        let moved = far.iter().filter(|f| **f > 10.0).count();
        println!("inside {inside}, close {close} of {moments}; {moved} moved");
        assert_eq!(inside, 0);
        assert!(close * 100 < moments, "{close} of {moments} too close");
        assert!(moved >= 50, "only {moved} went anywhere");
    }

    #[test]
    fn people_make_way_for_carts() {
        let chunks = town();
        // Pairs who talk in the middle of a lane, for good.
        let mut people: Vec<Person> = (0..20)
            .map(|k| {
                let at = |k: u32| DVec2::new(2.5, (k / 2) as f64 * 5.0 + (k % 2) as f64);
                let start = Start {
                    at: at(k),
                    role: Role::Talks(at(k ^ 1), f32::MAX),
                };
                Person::new(k * 7_919, Folk::East, None, start)
            })
            .collect();
        let mut close = f64::MAX;
        for frame in 0..60 * 60 {
            let front = DVec2::new(2.5, frame as f64 / 60.0 - 6.0);
            let mut others = Others::of(&people);
            for k in 0..4 {
                others.add(Other {
                    pos: front + DVec2::Y * 1.6 * k as f64,
                    seed: 0,
                    free: false,
                    cart: Some(Vec2::Y),
                });
            }
            for p in &mut people {
                p.step(&chunks, &others, &|_| 0.0, 1.0 / 60.0);
                close = close.min(p.figure.state.pos.distance(front));
            }
        }
        println!("nobody nearer to the front of the cart than {close:.2} m");
        assert!(close > 0.9);
    }
}
