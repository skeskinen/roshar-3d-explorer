//! Finds a place in a country that is worth looking at: a village or a ruin with hills or water behind it.

use glam::DVec2;
use rayon::prelude::*;
use roshar_gen::{camera_ground_z, dry_ground, ruins, shadesmar, villages};
use roshar_pack::{LoreEntry, Settlement, WorldPack};
use roshar_render::View;

use crate::{areas, destinations::look_at};

#[derive(Clone, Copy, PartialEq)]
enum What {
    Village,
    Ruin,
    Land,
}

/// Which way to look, at what, and how good that is.
#[derive(Clone, Copy)]
struct Outlook {
    at: DVec2,
    way: DVec2,
    what: What,
    score: f64,
}

/// Where the light comes from at noon.
const SUN: DVec2 = DVec2::new(0.78, -0.62);
/// How far to look around for hills and water.
const FAR_M: [f64; 6] = [1_100.0, 2_200.0, 3_800.0, 6_000.0, 9_500.0, 15_000.0];

/// A view within `reach` of `centre`, in the country of that name if its borders are known.
pub fn view(
    world: &WorldPack,
    entry: &LoreEntry,
    centre: DVec2,
    reach: f64,
    aspect: f32,
    time: f32,
) -> Option<View> {
    let borders = (world.lore.areas.iter()).find(|a| a.name == entry.name);
    let ours = |p: DVec2| {
        borders.is_none_or(|a| areas::inside(p, &a.outline)) && world.sample_macro_height(p) > 4.0
    };
    // Where the land rises and falls most, as far as the coarse map tells.
    const PLACES: usize = 160;
    let mut windows: Vec<(f64, DVec2)> = (0..PLACES)
        .map(|k| {
            let r = reach * ((k as f64 + 0.5) / PLACES as f64).sqrt();
            centre + DVec2::from_angle(k as f64 * 2.399) * r
        })
        .filter(|p| ours(*p))
        .map(|p| {
            let around = (0..24).map(|k| {
                let r = [4_000.0, 9_000.0, 15_000.0][k % 3];
                world.sample_macro_height(p + DVec2::from_angle(k as f64 * 0.785) * r) as f64
            });
            let (low, high) = around.fold((f64::MAX, f64::MIN), |(a, b), h| (a.min(h), b.max(h)));
            let shore = if low < 0.0 { 0.35 } else { 0.0 };
            (((high - low.max(0.0)) / 900.0).min(1.0) + shore, p)
        })
        .collect();
    windows.sort_by(|a, b| b.0.total_cmp(&a.0));
    windows.truncate(14);

    let best = (windows.par_iter())
        .flat_map_iter(|(_, p)| {
            let around = |far: f64, find: fn(&WorldPack, DVec2, DVec2) -> Vec<DVec2>| {
                let all = find(world, *p - far, *p + far).into_iter();
                all.filter(|v| ours(*v)).take(6)
            };
            let mut near: Vec<_> = around(6_000.0, villages)
                .map(|v| (v, What::Village))
                .collect();
            if near.is_empty() {
                near.extend(around(3_000.0, ruins).map(|v| (v, What::Ruin)));
            }
            near.push((*p, What::Land));
            near
        })
        .filter_map(|(at, what)| look_around(world, at, what))
        .max_by(|a, b| a.score.total_cmp(&b.score))?;

    let ground = camera_ground_z(world, best.at);
    let (back, up) = match best.what {
        What::Village => (165.0, 46.0),
        What::Ruin => (84.0, 27.0),
        What::Land => (420.0, 90.0),
    };
    let from = best.at - best.way * back + best.way.perp() * back * 0.28;
    let z = (ground + up).max(camera_ground_z(world, from) + up * 0.6);
    let to = (best.at + best.way * back * 0.7).extend(ground + up * 0.12);
    Some(look_at(from.extend(z), to, 55.0, aspect, time))
}

/// Over the roofs of a town, to where the land around it is most worth looking at.
pub fn town(world: &WorldPack, town: &Settlement, aspect: f32, time: f32) -> Option<View> {
    let best = look_around(world, town.pos, What::Land)?;
    let ground = camera_ground_z(world, town.pos);
    let r = roshar_gen::town_radius_m(world, town) as f64;
    let from = town.pos - best.way * r * 0.62 + best.way.perp() * r * 0.2;
    let up = (r * 0.13).clamp(38.0, 80.0);
    let z = (ground + up).max(camera_ground_z(world, from) + up);
    let to = (town.pos + best.way * r * 0.25).extend(ground - up * 0.25);
    Some(look_at(from.extend(z), to, 55.0, aspect, time))
}

/// The same for Shadesmar: a shore, looking along it over the beads if `sea`, or else to the hills of obsidian.
pub fn view_there(
    world: &WorldPack,
    sea: bool,
    centre: DVec2,
    reach: f64,
    aspect: f32,
    time: f32,
) -> Option<View> {
    // Land is beads there, and water stone.
    let sea_there = |p: DVec2| world.sample_macro_height(p) <= 0.0;
    let ground = |p: DVec2| shadesmar::ground_z(world, p);
    let stone = |p: DVec2| ground(p) > 0.0;
    let shores = (0..1_400).filter_map(|k| {
        // The first third near the middle.
        let reach = reach * [0.6, 1.2, 1.9][(k / 467).min(2)];
        let k = k % 467;
        let r = reach * ((k as f64 + 0.5) / 467.0).sqrt();
        let a = centre + DVec2::from_angle(k as f64 * 2.399) * r;
        let step = DVec2::from_angle(k as f64 * 1.7) * 9_000.0;
        let (mut a, mut b) = (a, a + step);
        if sea_there(a) == sea_there(b) {
            return None;
        }
        let first = stone(a);
        for _ in 0..14 {
            let middle = (a + b) * 0.5;
            if stone(middle) == first {
                a = middle;
            } else {
                b = middle;
            }
        }
        // Towards the beads.
        Some((
            b,
            (b - a).normalize_or_zero() * if first { 1.0 } else { -1.0 },
        ))
    });
    let mut shores: Vec<_> = shores.collect();
    let near = |p: &DVec2| p.distance(centre) < reach;
    if shores.is_empty() && !sea_there(centre) {
        // Rivers are banks of obsidian among the beads.
        for course in world.rivers.iter().map(|r| &r.points) {
            for w in course.windows(2).filter(|w| near(&w[0])) {
                let across = (w[1] - w[0]).perp().normalize_or_zero();
                shores.extend([(w[0], across), (w[0], -across)]);
            }
        }
        shores.retain(|(p, _)| stone(*p));
        // A few hundred will do.
        let every = shores.len() / 400 + 1;
        shores = shores.into_iter().step_by(every).collect();
    }
    let open = shores.is_empty();
    if open {
        shores.extend((0..300).map(|k| {
            let r = reach * 0.5 * ((k as f64 + 0.5) / 300.0).sqrt();
            (
                centre + DVec2::from_angle(k as f64 * 2.399) * r,
                DVec2::ZERO,
            )
        }));
    }
    let best = (shores.par_iter())
        .flat_map_iter(|&(at, out)| (0..12).map(move |k| (at, out, k)))
        .map(|(at, out, k)| {
            let way = DVec2::from_angle(k as f64 * std::f64::consts::TAU / 12.0);
            let from = at - out * 25.0 - way * 60.0;
            let mut beads = 0.0;
            let mut hills = 0.0f64;
            for far in FAR_M.map(|f| f * 0.35) {
                for aside in [-0.35, 0.0, 0.35] {
                    let p = from + (way + way.perp() * aside) * far;
                    if stone(p) {
                        hills =
                            hills.max((ground(p) - ground(from) - 20.0).atan2(far).to_degrees());
                    } else {
                        beads += 1.0 / 18.0;
                    }
                }
            }
            let wanted = if sea { 0.55 } else { 0.3 };
            // Both kinds of ground before one's feet.
            let left = stone(from + (way * 1.0 + way.perp() * 0.45) * 130.0);
            let right = stone(from + (way * 1.0 - way.perp() * 0.45) * 130.0);
            let both = if left != right { 0.6 } else { 0.0 };
            let score = 1.0 + both - f64::abs(beads - wanted) * 2.0
                - from.distance(centre) / reach * 0.15 + (hills / 9.0).min(1.0)
                - (hills - 16.0).max(0.0) * 0.1
                // Its small sun is in the southwest, low over the ground, and blinds.
                - (way.dot(DVec2::new(-0.57, -0.82)) - 0.25).max(0.0) * 1.5;
            (score, from, way)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    let (_, from, way) = best;
    let z = ground(from).max(ground(from + way * 60.0)) + if open { 70.0 } else { 24.0 };
    let to = (from + way * 260.0).extend(z - 40.0);
    Some(look_at(from.extend(z), to, 55.0, aspect, time))
}

fn look_around(world: &WorldPack, at: DVec2, what: What) -> Option<Outlook> {
    let here = dry_ground(world, at)? as f64;
    (0..16)
        .map(|k| {
            let way = DVec2::from_angle(k as f64 * std::f64::consts::TAU / 16.0);
            let (mut skyline, mut wet, mut blocked) = (0.0f64, 0, 0.0f64);
            for far in FAR_M {
                let p = at + way * far;
                let up = match dry_ground(world, p) {
                    Some(z) => (z as f64 - here).atan2(far).to_degrees(),
                    None => {
                        wet += 1;
                        0.0
                    }
                };
                skyline = skyline.max(up);
                if far < 2_000.0 {
                    blocked = blocked.max(up - 7.0);
                }
            }
            // Something high, some water but not only that, and a free view.
            let score = (skyline / 8.0).min(1.0) + [0.0, 0.35, 0.45, 0.4, 0.2, 0.1, 0.0][wet]
                - blocked.max(0.0) * 0.12
                - (way.dot(SUN) + 0.2).max(0.0) * 0.5
                + if what == What::Land { 0.0 } else { 0.55 };
            Outlook {
                at,
                way,
                what,
                score,
            }
        })
        .max_by(|a, b| a.score.total_cmp(&b.score))
}
