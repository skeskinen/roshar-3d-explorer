//! Plans for the towns that have none in `world/cities`: as large as their people need, only on dry and level ground,
//! with streets from a square to where the roads arrive and to the sides that have none, and built in the manner of
//! their nation. `city` builds them like all others. Made once, when the world is packed.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{DVec2, Vec2};
use rayon::prelude::*;
use roshar_pack::{
    Biome, CityPlan, CityStyle, Civic, CivicKind, Material, Settlement, SettlementKind, Strip,
    Ward, WorldPack,
};

use crate::geology::geo_sample;
use crate::habitation::ArchStyle;
use crate::noise::{hash2, splitmix64, u64_to_f32};
use crate::sample_height;

/// Directions in which the outline of a town is measured.
const WAYS: usize = 64;

pub(crate) fn town_plans(world: &WorldPack) -> Vec<CityPlan> {
    // Decoding the land takes all threads itself, which must not wait for one of them.
    crate::land::land(world);
    (world.settlements.par_iter())
        .filter(|s| {
            use SettlementKind::*;
            matches!(s.kind, Capital | City | Town)
                && !world.cities.iter().any(|c| c.settlement == s.name)
                && !world
                    .warcamps
                    .iter()
                    .any(|c| c.center.distance(s.pos) < 2_000.0)
        })
        .filter_map(|s| plan(world, s))
        .collect()
}

struct Dice(u64);

impl Dice {
    fn unit(&mut self) -> f32 {
        self.0 = splitmix64(self.0);
        u64_to_f32(self.0)
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

/// Distance of the edge from the middle, for every direction.
struct Outline([f32; WAYS]);

impl Outline {
    fn at(&self, a: f32) -> f32 {
        let t = (a / TAU).rem_euclid(1.0) * WAYS as f32;
        let (i, f) = (t as usize % WAYS, t.fract());
        self.0[i] + (self.0[(i + 1) % WAYS] - self.0[i]) * f
    }

    fn area(&self) -> f32 {
        (0..WAYS)
            .map(|i| 0.5 * self.0[i] * self.0[(i + 1) % WAYS] * (TAU / WAYS as f32).sin())
            .sum()
    }

    /// As far as `limit` lets it, with an area of `area` where possible.
    fn grown(shape: &[f32; WAYS], limit: &[f32; WAYS], area: f32) -> Self {
        let mean = (area / PI).sqrt();
        let of = |scale: f32| {
            let mut r: [f32; WAYS] =
                std::array::from_fn(|i| (mean * scale * shape[i]).min(limit[i]));
            // No spikes between two obstacles.
            for _ in 0..2 {
                for i in 0..2 * WAYS {
                    let (i, before) = (i % WAYS, (i + WAYS - 1) % WAYS);
                    r[i] = r[i].min(r[before] * 1.09);
                }
                for i in (0..2 * WAYS).rev() {
                    let (i, after) = (i % WAYS, (i + 1) % WAYS);
                    r[i] = r[i].min(r[after] * 1.09);
                }
            }
            Self(r)
        };
        let (mut lo, mut hi) = (0.6, 1.7);
        for _ in 0..12 {
            let mid = (lo + hi) * 0.5;
            if of(mid).area() < area {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        of(hi)
    }
}

/// Difference of two directions, from -PI to PI.
fn turn(a: f32, b: f32) -> f32 {
    (a - b + PI).rem_euclid(TAU) - PI
}

fn plan(world: &WorldPack, s: &Settlement) -> Option<CityPlan> {
    let here = geo_sample(world, s.pos);
    let manner = ArchStyle::from_site(here.biome, s.region_id);
    if manner == ArchStyle::Purelake
        || matches!(here.biome, Biome::AimianRuins | Biome::ShatteredPlains)
        || here.is_water
    {
        return None;
    }
    let mut dice = Dice(hash2(0x70A1, s.seed as i64, s.population as i64));
    let radius = 270.0 * (s.population as f32 / 10_000.0).powf(0.36);

    let height = |p: Vec2| sample_height(world, s.pos + p.as_dvec2());
    let dry = |p: Vec2| {
        let g = geo_sample(world, s.pos + p.as_dvec2());
        !g.is_water && !g.ground.is_water() && g.height > 0.9 && g.chasm < 0.1 && g.wetness < 0.9
    };
    let way = |i: usize| Vec2::from_angle(i as f32 / WAYS as f32 * TAU);
    let limit: [f32; WAYS] = std::array::from_fn(|i| {
        const STEP_M: f32 = 14.0;
        let (mut r, mut reached) = (42.0, 42.0);
        let mut before = height(way(i) * r);
        // A bump is no obstacle, a slope is.
        let mut steep = 0;
        while r < radius * 1.5 && steep < 2 {
            r += STEP_M;
            let p = way(i) * r;
            if !dry(p) {
                break;
            }
            let z = height(p);
            steep = if (z - before).abs() > STEP_M * 0.27 {
                steep + 1
            } else {
                0
            };
            before = z;
            if steep == 0 {
                reached = r;
            }
        }
        // Room for a way along the water.
        reached - 6.0
    });
    let (a, b, c) = (
        dice.range(0.0, TAU),
        dice.range(0.0, TAU),
        dice.range(0.0, TAU),
    );
    let shape = std::array::from_fn(|i| {
        let t = i as f32 / WAYS as f32 * TAU;
        1.0 + 0.13 * (2.0 * t + a).sin() + 0.08 * (3.0 * t + b).sin() + 0.05 * (7.0 * t + c).sin()
    });
    let edge = Outline::grown(&shape, &limit, PI * radius * radius);
    let radius = (edge.area() / PI).sqrt();

    // Where the roads come in.
    let mut streets: Vec<f32> = Vec::new();
    for road in &world.roads {
        for w in road.points.windows(2) {
            let (p, q) = ((w[0] - s.pos).as_vec2(), (w[1] - s.pos).as_vec2());
            let inside = |p: Vec2| p.length() < edge.at(p.to_angle());
            if p.length().min(q.length()) > radius * 3.0 + p.distance(q) || inside(p) == inside(q) {
                continue;
            }
            let (mut a, mut b) = if inside(p) { (p, q) } else { (q, p) };
            for _ in 0..16 {
                let mid = (a + b) * 0.5;
                if inside(mid) { a = mid } else { b = mid }
            }
            let to = a.to_angle();
            if streets.iter().all(|&s| turn(s, to).abs() > 0.45) {
                streets.push(to);
            }
        }
    }
    let gates: Vec<Vec2> = (streets.iter())
        .map(|&a| Vec2::from_angle(a) * edge.at(a))
        .collect();
    let least = match radius {
        r if r < 330.0 => 4,
        r if r < 520.0 => 5,
        _ => 7,
    };
    if streets.is_empty() {
        streets.push(dice.range(-PI, PI));
    }
    loop {
        streets.sort_by(f32::total_cmp);
        let gap = |i: usize| {
            let next = streets[(i + 1) % streets.len()];
            let d = (next - streets[i]).rem_euclid(TAU);
            if streets.len() == 1 { TAU } else { d }
        };
        let widest = (0..streets.len()).max_by(|&i, &j| gap(i).total_cmp(&gap(j)))?;
        if gap(widest) < TAU / least as f32 * 1.35 {
            break;
        }
        let new = streets[widest] + gap(widest) * dice.range(0.43, 0.57);
        streets.push((new + PI).rem_euclid(TAU) - PI);
    }

    let airy = if manner == ArchStyle::Shin { 1.45 } else { 1.0 };
    let square = (17.0 + 0.045 * radius).clamp(28.0, 50.0);
    let rings: &[f32] = match radius {
        r if r < 320.0 => &[1.0],
        r if r < 520.0 => &[0.56, 1.0],
        _ => &[0.38, 0.69, 1.0],
    };
    let wide = |on: f32| if on > 520.0 { 7.0 } else { 5.0 };
    let mut wards = Vec::new();
    let mut sectors = Vec::new();
    for i in 0..streets.len() {
        let from = streets[i];
        let open = (streets[(i + 1) % streets.len()] - from).rem_euclid(TAU);
        sectors.push((from, open));
        for (k, &outer) in rings.iter().enumerate() {
            let near = |a: f32| match k {
                0 => square + 1.0,
                _ => (edge.at(a) * rings[k - 1] + 3.6).max(square + 1.0),
            };
            let far = |a: f32| {
                let rim = if k + 1 == rings.len() { 10.0 } else { 3.6 };
                edge.at(a) * outer - rim
            };
            let arc = |r: &dyn Fn(f32) -> f32, back: bool| {
                let n = (open / 0.12).ceil() as usize;
                let mut pts = Vec::new();
                for j in 0..=n {
                    let t = open * j as f32 / n as f32;
                    // Beside the streets the edges run along them.
                    let rr = r(from + t);
                    let off = (wide(radius) / rr).min(0.45).asin();
                    let a = from + t.clamp(off, (open - off).max(off));
                    pts.push(Vec2::from_angle(a) * r(a));
                }
                pts.dedup_by(|a, b| a.distance(*b) < 1.0);
                if back {
                    pts.reverse();
                }
                pts
            };
            let mid = from + open * 0.5;
            if far(mid) - near(mid) < 24.0 {
                continue;
            }
            let mut outline = arc(&far, false);
            outline.extend(arc(&near, true));
            // Along one of its two streets, or across the way out.
            let yaw = match (k + i) % 3 {
                0 => from,
                1 => from + open,
                _ => mid + FRAC_PI_2,
            };
            wards.push(Ward {
                outline: simplified(outline),
                yaw: yaw + dice.range(-0.08, 0.08),
                block_m: Vec2::new(dice.range(48.0, 66.0), dice.range(27.0, 34.0)) * airy,
                street_m: dice.range(4.6, 6.4) * airy,
                taller: if k == 0 && rings.len() > 1 { 0.6 } else { 0.0 },
            });
        }
    }

    let mut civics = vec![Civic {
        kind: CivicKind::Market,
        pos: Vec2::ZERO,
        yaw: 0.0,
        size: square / CivicKind::Market.half_m().x,
    }];
    let size = (radius / 330.0).clamp(0.85, 1.45);
    // The widest sectors have room for the temple and the rest.
    sectors.sort_by(|a, b| b.1.total_cmp(&a.1));
    let vorin = matches!(
        manner,
        ArchStyle::Vorin | ArchStyle::Thaylen | ArchStyle::Reshi
    );
    let temple = if manner == ArchStyle::Shin {
        // A hall of wood for everybody instead.
        CivicKind::Manor
    } else if vorin {
        CivicKind::Chapel
    } else {
        CivicKind::Hall
    };
    let mid = |k: usize| {
        let (from, open) = sectors[k % sectors.len()];
        from + open * 0.5
    };
    let mut place = |kind: CivicKind, a: f32, r: f32, size: f32| {
        civics.push(Civic {
            kind,
            pos: Vec2::from_angle(a) * r,
            yaw: a + PI,
            size,
        });
    };
    let deep = temple.half_m().y * size;
    place(temple, mid(0), square + 2.0 + deep, size);
    if s.has_oathgate {
        let r = square + 2.0 + CivicKind::Oathgate.half_m().y + 8.0;
        place(CivicKind::Oathgate, mid(1), r, 1.0);
    }
    // The citylord looks down on the town.
    let used = 1 + s.has_oathgate as usize;
    let seat = (used..sectors.len().max(used + 1))
        .flat_map(|k| [0.5f32, 0.62, 0.74].map(|f| Vec2::from_angle(mid(k)) * edge.at(mid(k)) * f))
        .filter(|p| {
            let zs = [Vec2::X, Vec2::Y, Vec2::NEG_X, Vec2::NEG_Y].map(|d| height(*p + d * 20.0));
            let (lo, hi) = zs
                .iter()
                .fold((f32::MAX, f32::MIN), |(l, h), z| (l.min(*z), h.max(*z)));
            hi - lo < 5.0 && p.length() > square + 50.0
        })
        .max_by(|p, q| height(*p).total_cmp(&height(*q)));
    if let Some(p) = seat.filter(|_| manner != ArchStyle::Shin) {
        place(CivicKind::Manor, p.to_angle(), p.length(), size.min(1.2));
    }

    // Whole blocks around these are gardens.
    let gardens = if manner == ArchStyle::Shin {
        9
    } else {
        (radius / 190.0) as usize
    };
    let parks = (0..gardens)
        .map(|_| {
            let a = dice.range(0.0, TAU);
            let c = Vec2::from_angle(a) * edge.at(a) * dice.range(0.35, 0.8);
            let r = dice.range(20.0, 34.0);
            (0..12)
                .map(|k| c + Vec2::from_angle(k as f32 / 12.0 * TAU) * r)
                .collect()
        })
        .collect();

    let mut style = style_of(manner, s.region_id, &mut dice);
    let guarded = matches!(s.kind, SettlementKind::Capital | SettlementKind::City)
        && manner != ArchStyle::Shin;
    let wall: Vec<Vec2> = (0..WAYS).rev().map(|i| way(i) * edge.0[i]).collect();
    // Towns only have a wall against the storms, on the side they come from.
    let wall_ends = (!guarded && s.population > 24_000 && style.wall_height_m > 0.0)
        .then(|| [1.05f32, -1.05].map(|a| Vec2::from_angle(a) * edge.at(a)));
    if guarded {
        style.wall_height_m = 11.0;
    } else if wall_ends.is_none() {
        style.wall_height_m = 0.0;
    }
    let gates = if gates.is_empty() {
        streets[..1]
            .iter()
            .map(|&a| Vec2::from_angle(a) * edge.at(a))
            .collect()
    } else {
        gates
    };
    Some(CityPlan {
        settlement: s.name.clone(),
        center: s.pos,
        gates,
        wall_ends,
        piers: piers(world, s.pos, &edge, guarded),
        wall,
        wards,
        civics,
        parks,
        style,
        ..Default::default()
    })
}

/// Without the points that lie on a straight line between their neighbours.
fn simplified(outline: Vec<Vec2>) -> Vec<Vec2> {
    let n = outline.len();
    (0..n)
        .filter(|&i| {
            let (a, b, c) = (outline[(i + n - 1) % n], outline[i], outline[(i + 1) % n]);
            (b - a)
                .normalize_or_zero()
                .perp_dot((c - b).normalize_or_zero())
                .abs()
                > 0.02
        })
        .map(|i| outline[i].round())
        .collect()
}

/// Jetties where the town lies by the sea or a lake that is deep enough for boats.
fn piers(world: &WorldPack, center: DVec2, edge: &Outline, walled: bool) -> Vec<Strip> {
    let wet = |p: Vec2| {
        let g = geo_sample(world, center + p.as_dvec2());
        g.is_water && g.height < -1.2
    };
    let mut out: Vec<Strip> = Vec::new();
    for i in 0..WAYS {
        let a = i as f32 / WAYS as f32 * TAU;
        let (d, r) = (Vec2::from_angle(a), edge.at(a));
        let Some(k) = (0..24).find(|&k| wet(d * (r + 6.0 * k as f32))) else {
            continue;
        };
        let shore = d * (r + 6.0 * k as f32);
        let long = if walled { 62.0 } else { 44.0 };
        let clear = (1..=8).all(|k| wet(shore + d * (long + 14.0) * k as f32 / 8.0));
        // Boats need deep water, and people must get to them from the beach.
        let Some(dry) = (1..=60).map(|k| shore - d * 2.0 * k as f32).find(|p| {
            let g = geo_sample(world, center + p.as_dvec2());
            !g.is_water && g.height > 0.5
        }) else {
            continue;
        };
        let from = dry - d * 4.0;
        if clear && out.len() < 6 && out.iter().all(|s| s.from.distance(from) > 74.0) {
            out.push(Strip {
                from,
                to: shore + d * long,
                half_m: 2.6,
            });
        }
    }
    out
}

fn style_of(manner: ArchStyle, nation: u16, dice: &mut Dice) -> CityStyle {
    let mut s = CityStyle {
        wall_rock: false,
        wall_height_m: 7.0,
        farms: true,
        ..Default::default()
    };
    match (manner, nation) {
        // Painted clay on frames of wood under thatch: no stone is cut in Shinovar.
        (ArchStyle::Shin, _) => {
            s.houses = vec![
                [0.94, 0.88, 0.76],
                [0.90, 0.66, 0.46],
                [0.62, 0.74, 0.72],
                [0.92, 0.80, 0.52],
                [0.78, 0.46, 0.38],
            ];
            s.roofs = vec![[1.55, 1.00, 0.52], [1.30, 0.82, 0.46], [1.25, 0.98, 0.52]];
            s.roof_kinds = [0.0, 0.70, 0.30, 0.0];
            s.storeys = [0.34, 0.48, 0.18, 0.0];
            s.pitch = 1.35;
            s.plot_m = [8.5, 14.0];
            s.depth_m = 9.0;
            s.wall_height_m = 0.0;
            s.banner = [0.86, 0.84, 0.74];
        }
        (ArchStyle::Reshi, _) => {
            s.houses = vec![
                [0.82, 0.62, 0.42],
                [0.44, 0.66, 0.62],
                [0.88, 0.52, 0.34],
                [0.92, 0.82, 0.60],
            ];
            s.roofs = vec![[0.84, 0.70, 0.46], [0.70, 0.58, 0.40], [0.56, 0.66, 0.50]];
            s.roof_kinds = [0.06, 0.44, 0.50, 0.0];
            s.lee = 0.15;
            s.storeys = [0.42, 0.46, 0.12, 0.0];
            s.pitch = 1.3;
            s.wall_tint = [0.78, 0.76, 0.68];
            s.banner = [0.18, 0.58, 0.56];
            s.cloth = vec![[0.90, 0.46, 0.20], [0.18, 0.56, 0.58], [0.92, 0.80, 0.40]];
        }
        (ArchStyle::Makabak, _) => {
            s.houses = vec![
                [0.94, 0.80, 0.58],
                [0.90, 0.66, 0.46],
                [0.96, 0.90, 0.78],
                [0.84, 0.58, 0.42],
                [0.70, 0.78, 0.72],
            ];
            s.roofs = vec![[0.90, 0.62, 0.42], [0.86, 0.74, 0.54]];
            s.roof_kinds = [0.76, 0.0, 0.10, 0.14];
            s.storeys = [0.16, 0.40, 0.32, 0.12];
            s.pitch = 0.6;
            s.front = Material::Lattice;
            s.bronze_domes = 0.5;
            s.cloth = vec![
                [0.86, 0.36, 0.16],
                [0.94, 0.70, 0.22],
                [0.16, 0.48, 0.50],
                [0.70, 0.18, 0.26],
                [0.94, 0.88, 0.74],
            ];
            s.wall_tint = [0.92, 0.78, 0.58];
            s.banner = [0.86, 0.62, 0.18];
        }
        (ArchStyle::Iriali, _) => {
            s.houses = vec![
                [0.88, 0.60, 0.38],
                [0.92, 0.76, 0.48],
                [0.80, 0.48, 0.34],
                [0.90, 0.84, 0.68],
            ];
            s.roofs = vec![[1.16, 0.84, 0.38], [0.96, 0.60, 0.38], [0.64, 0.68, 0.66]];
            s.roof_kinds = [0.20, 0.46, 0.30, 0.04];
            s.storeys = [0.12, 0.40, 0.38, 0.10];
            s.pitch = 1.1;
            s.bronze_domes = 0.8;
            s.wall_tint = [0.86, 0.68, 0.50];
            s.banner = [0.92, 0.70, 0.18];
        }
        // Babatharnam and Tu Bayla.
        (_, 11 | 12) => {
            s.houses = vec![
                [0.88, 0.74, 0.60],
                [0.76, 0.56, 0.46],
                [0.92, 0.86, 0.74],
                [0.68, 0.66, 0.56],
            ];
            s.roofs = vec![[0.62, 0.72, 0.66], [0.86, 0.60, 0.46], [0.78, 0.74, 0.62]];
            s.roof_kinds = [0.44, 0.16, 0.24, 0.16];
            s.lee = 0.30;
            s.storeys = [0.34, 0.44, 0.20, 0.02];
            s.pitch = 0.8;
            s.bronze_domes = 0.2;
            s.wall_tint = [0.84, 0.72, 0.60];
            s.banner = [0.36, 0.52, 0.42];
        }
        // Herdaz.
        (_, 13) => {
            s.houses = vec![
                [0.90, 0.74, 0.52],
                [0.84, 0.60, 0.42],
                [0.78, 0.70, 0.58],
                [0.92, 0.84, 0.70],
            ];
            s.roofs = vec![[0.80, 0.62, 0.46], [0.70, 0.62, 0.52], [0.86, 0.72, 0.52]];
            s.roof_kinds = [0.72, 0.16, 0.12, 0.0];
            s.lee = 0.45;
            s.storeys = [0.46, 0.44, 0.10, 0.0];
            s.pitch = 0.6;
            s.wall_tint = [0.82, 0.70, 0.54];
            s.banner = [0.72, 0.30, 0.16];
        }
        // Jah Keved.
        (_, 5) => {
            s.houses = vec![
                [0.82, 0.66, 0.54],
                [0.70, 0.50, 0.42],
                [0.88, 0.80, 0.68],
                [0.64, 0.60, 0.56],
                [0.78, 0.72, 0.60],
            ];
            s.roofs = vec![[0.92, 0.52, 0.40], [0.74, 0.58, 0.50], [0.58, 0.60, 0.64]];
            s.roof_kinds = [0.10, 0.54, 0.36, 0.0];
            s.lee = 0.48;
            s.storeys = [0.28, 0.52, 0.20, 0.0];
            s.wall_tint = [0.78, 0.68, 0.60];
            s.banner = [0.66, 0.14, 0.14];
        }
        // The Unclaimed Hills and Natanatan: grey-blue stone, all of it low.
        (_, 3 | 4) => {
            s.houses = vec![
                [0.62, 0.68, 0.74],
                [0.52, 0.58, 0.64],
                [0.74, 0.74, 0.72],
                [0.66, 0.60, 0.54],
            ];
            s.roofs = vec![[0.52, 0.58, 0.66], [0.60, 0.60, 0.60], [0.56, 0.64, 0.58]];
            s.roof_kinds = [0.24, 0.40, 0.36, 0.0];
            s.lee = 0.82;
            s.storeys = [0.60, 0.36, 0.04, 0.0];
            s.wall_tint = [0.62, 0.66, 0.72];
            s.banner = [0.24, 0.40, 0.56];
        }
        // Alethkar and whoever else fears the storms.
        _ => {
            s.houses = vec![
                [0.80, 0.74, 0.64],
                [0.68, 0.62, 0.56],
                [0.86, 0.80, 0.68],
                [0.74, 0.60, 0.48],
                [0.62, 0.62, 0.60],
            ];
            s.roofs = vec![
                [0.72, 0.66, 0.56],
                [0.60, 0.62, 0.62],
                [0.62, 0.68, 0.52],
                [0.78, 0.62, 0.50],
            ];
            s.roof_kinds = [0.16, 0.56, 0.28, 0.0];
            s.lee = 0.74;
            s.storeys = [0.52, 0.40, 0.08, 0.0];
            s.wall_tint = [0.74, 0.70, 0.64];
        }
    }
    // Every town has a tone of its own.
    let tone: [f32; 3] = std::array::from_fn(|_| dice.range(0.95, 1.05));
    for c in s.houses.iter_mut().chain(&mut s.roofs) {
        *c = std::array::from_fn(|k| c[k] * tone[k]);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use roshar_pack::polygon_distance;

    #[test]
    fn every_town_has_streets_and_a_square_on_dry_ground() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        let mut piers = 0;
        for s in &world.settlements {
            use SettlementKind::*;
            if !matches!(s.kind, Capital | City | Town) {
                continue;
            }
            let plan = (world.cities.iter())
                .find(|c| c.settlement == s.name)
                .unwrap_or_else(|| panic!("{} has no plan", s.name));
            if plan.civics.is_empty() {
                // Drawn by hand.
                continue;
            }
            for p in &plan.piers {
                let at = |p: Vec2| geo_sample(world, s.pos + p.as_dvec2());
                assert!(!at(p.from).is_water, "{}: a pier begins at sea", s.name);
                assert!(at(p.to).is_water, "{}: a pier ends on land", s.name);
                piers += 1;
            }
            assert!(plan.wards.len() >= 4, "{}: {}", s.name, plan.wards.len());
            assert!(!plan.gates.is_empty(), "{}", s.name);
            for p in &plan.wall {
                let g = geo_sample(world, s.pos + p.as_dvec2());
                assert!(!g.is_water, "{}: the edge at {p} is in the water", s.name);
            }
            for (i, c) in plan.civics.iter().enumerate() {
                let r = c.kind.half_m().min_element() * c.size;
                assert!(
                    polygon_distance(&plan.wall, c.pos) < -r * 0.9,
                    "{}: {:?} stands outside",
                    s.name,
                    c.kind
                );
                for o in &plan.civics[..i] {
                    let both = r + o.kind.half_m().min_element() * o.size;
                    assert!(
                        c.pos.distance(o.pos) > both,
                        "{}: {:?} stands on {:?}",
                        s.name,
                        c.kind,
                        o.kind
                    );
                }
            }
            for w in &plan.wards {
                let area: f32 = (0..w.outline.len())
                    .map(|i| w.outline[i].perp_dot(w.outline[(i + 1) % w.outline.len()]))
                    .sum();
                assert!(area > 0.0, "{}: a ward goes the wrong way round", s.name);
            }
        }
        assert!(piers > 20, "only {piers} piers");
    }
}
