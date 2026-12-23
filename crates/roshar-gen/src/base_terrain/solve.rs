//! Offline solver: uplift from the traced mountain mask, stream-power incision on a coarse-to-fine
//! grid pyramid, drawn rivers imposed on the flow network.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::DVec2;
use rayon::prelude::*;
use roshar_lore::terrain::{CountryStyle, TerrainControls, Water};

use super::grid::{Grid, coast_distance_km, storm_energy};
use super::{BaseMap, BaseRiver, SEED, Surface};
use crate::noise::{fbm2, hash2, ridged_fbm2, smoothstep, u64_to_f32};

/// Stream-power area exponent in mountains; plains use a much smaller one, which spreads the fall
/// evenly along rivers and leaves little local relief.
const M_MOUNTAIN: f32 = 0.46;
const M_PLAIN: f32 = 0.27;
/// Dissected hill country outside the ranges.
const M_HILLS: f32 = 0.55;
const HEAD_KM2: f32 = 14.0;
/// Bed at drainage sinks, below the water surface.
const PURELAKE_BED_Z: f32 = 0.6;
const D8: [(i32, i32); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];
/// Drainage (km2) from which a flow path is kept as a river, and the floor given to drawn rivers.
pub(super) const RIVER_AREA_KM2: f32 = 2_000.0;
const DRAWN_AREA_KM2: f32 = 6_000.0;

/// What the solver must respect at each node: water bodies and their levels.
pub struct Coast {
    pub surface: Vec<Surface>,
    /// Signed distance to the shore, kilometres, positive on land.
    pub shore: Vec<f32>,
    /// Water surface height; only read on water nodes.
    pub level: Vec<f32>,
}

impl Coast {
    /// The coastline traced from the official map.
    pub fn traced(c: &TerrainControls, g: &Grid) -> Self {
        let mut o = Self {
            surface: Vec::with_capacity(g.len()),
            shore: Vec::with_capacity(g.len()),
            level: vec![0.0; g.len()],
        };
        for i in 0..g.len() {
            let (shore, water) = c.coast.at(g.pos(i));
            o.shore.push(shore);
            o.surface.push(match water {
                None => Surface::Land,
                Some(Water::Sea) => Surface::Sea,
                Some(Water::Purelake) => Surface::Purelake,
                Some(Water::Lake) => Surface::Lake,
            });
            if water == Some(Water::Lake) {
                o.level[i] = lake_level(c, g.pos(i));
            }
        }
        o
    }
}

/// Level of the authored lake closest to `p`.
fn lake_level(c: &TerrainControls, p: DVec2) -> f32 {
    c.lakes
        .iter()
        .min_by(|a, b| a.at.distance(p).total_cmp(&b.at.distance(p)))
        .map_or(0.0, |l| l.level_m)
}

fn neighbour(g: &Grid, i: usize, k: usize) -> Option<usize> {
    let (x, y) = ((i % g.w) as i32 + D8[k].0, (i / g.w) as i32 + D8[k].1);
    (x >= 0 && y >= 0 && x < g.w as i32 && y < g.h as i32).then(|| y as usize * g.w + x as usize)
}

/// Static per-level constraints.
struct Fields {
    sink: Vec<u8>,
    surface: Vec<Surface>,
    level: Vec<f32>,
    shore: Vec<f32>,
    /// Extra routing height inside unbroken ranges, so that only drawn rivers cross them.
    divide: Vec<f32>,
    /// Regional mean elevation the uplift is steered towards.
    target: Vec<f32>,
    /// Erodibility and area exponent.
    k: Vec<f32>,
    m: Vec<f32>,
    /// Catchment (km2) below which slopes creep and wash but hold no channel, so they stand steeper.
    head: Vec<f32>,
    /// Steepest allowed slope to the receiver.
    cap: Vec<f32>,
    /// Routing level of drawn-river nodes, NaN elsewhere.
    drawn: Vec<f32>,
}

/// Summit height and `broken` near `p`, interpolated between the authored range entries.
fn range_character(c: &TerrainControls, p: DVec2) -> (f32, f32) {
    let (mut s, mut b, mut w) = (0.0f64, 0.0f64, 0.0f64);
    for r in &c.ranges {
        for q in &r.points_km {
            let d2 = (*q * 1_000.0 - p).length_squared() / 1e8 + 9.0;
            let k = 1.0 / (d2 * d2);
            s += k * r.peak_m as f64;
            b += k * r.broken as f64;
            w += k;
        }
    }
    let w = w.max(1e-30);
    ((s / w) as f32, (b / w) as f32)
}

/// Shape of the traced ranges at every node: signed distance to the drawn outline (positive
/// inside) and the local half-width of the range, both in kilometres.
fn range_shape(g: &Grid, c: &TerrainControls) -> (Vec<f32>, Vec<f32>) {
    let inside: Vec<u8> = (0..g.len())
        .into_par_iter()
        .map(|i| (c.mountains.sample(g.pos(i)) > 0.5) as u8)
        .collect();
    let outside: Vec<u8> = inside.iter().map(|v| 1 - v).collect();
    let none = vec![0u8; g.len()];
    let din = coast_distance_km(g, &outside);
    let dout = coast_distance_km(g, &inside);
    let signed: Vec<f32> = din
        .iter()
        .zip(&dout)
        .map(|(a, b)| a - b.min(400.0))
        .collect();
    let half = g.blur(&g.max_filter(&din, 90_000.0), &none, 30_000.0);
    (g.blur(&signed, &none, 6_000.0), half)
}

/// Organic `0..1` membership of a disc: the radius wobbles and the edge fades.
pub(super) fn soft_disc(p: DVec2, center: DVec2, radius_m: f64, seed: u64) -> f32 {
    let r = (p.distance(center) / radius_m) as f32;
    if r > 1.6 {
        return 0.0;
    }
    let n = fbm2(seed, p / 70_000.0, 3, 2.1, 0.5) * 0.28;
    1.0 - smoothstep(0.78, 1.14, r + n)
}

/// Landform weights at `p`: highland, storm, mesa, soft.
fn country(c: &TerrainControls, p: DVec2) -> [f32; 4] {
    let mut o = [0.0f32; 4];
    for (n, r) in c.countries.iter().enumerate() {
        let k = match r.style {
            CountryStyle::Highland => 0,
            CountryStyle::Storm => 1,
            CountryStyle::Mesa => 2,
            CountryStyle::Soft => 3,
        };
        for q in &r.points_km {
            let w = soft_disc(p, *q * 1e3, r.radius_km * 1e3, SEED ^ (100 + n as u64));
            o[k] = o[k].max(w);
        }
    }
    o
}

/// Hills outside the ranges at one node.
struct Hills {
    /// Added to the regional mean the uplift is steered to.
    lift: f32,
    /// `0..1`: how deeply the country is cut.
    cut: f32,
    /// `0..1` tops of tablelands, which stay whole while their margins are cut.
    level: f32,
    /// Natural log of the rock's erodibility relative to its surroundings.
    soft: f32,
}

/// Low ranges, isolated hills, tablelands and storm ridges of open country. `open` `0..1` holds
/// them back near water and on authored flats.
fn hills(p: DVec2, style: [f32; 4], open: f32) -> Hills {
    let [high, storm, mesa, gentle] = style;
    // What one region of about 50 km is like: some stay flat, others are rugged.
    let mood = fbm2(SEED ^ 40, p / 120_000.0, 3, 2.3, 0.6) + 0.10 + 0.22 * high + 0.08 * storm;
    let mood = smoothstep(-0.50, 0.42, mood);
    // Even at the rugged end keep the lowland erosion exponent below the mountains'.
    let cut = open * (0.32 + 0.13 * mood + 0.14 * mesa + 0.12 * storm) * (1.0 - 0.30 * gentle);
    // Low ranges tens of kilometres long.
    let bent = p + DVec2::new(
        fbm2(SEED ^ 41, p / 60_000.0, 2, 2.0, 0.5) as f64,
        fbm2(SEED ^ 42, p / 60_000.0, 2, 2.0, 0.5) as f64,
    ) * 22_000.0;
    let chain = smoothstep(
        0.50,
        0.92,
        ridged_fbm2(SEED ^ 43, bent / 88_000.0, 3, 2.1, 0.5),
    );
    // Hills standing alone or in small groups.
    let knob = smoothstep(0.16, 0.52, fbm2(SEED ^ 44, bent / 27_000.0, 3, 2.1, 0.5));
    // Streamlined ridges, four times as long as wide, bending gently.
    let along = DVec2::new(bent.x / 46_000.0, bent.y / 11_000.0);
    let rib = fbm2(SEED ^ 45, along, 3, 2.0, 0.5);
    // Tablelands: hard caps with sharp margins, in two sizes.
    let table = fbm2(SEED ^ 46, bent / 70_000.0, 4, 2.2, 0.55);
    let top = smoothstep(-0.04, 0.08, table);
    let margin = 4.0 * top * (1.0 - top);

    let plain = (1.0 - storm.max(mesa)).max(0.0);
    let rolling = 105.0 + 45.0 * chain;
    let lift = plain * rolling * (1.0 + 0.45 * high)
        + storm * (175.0 + 380.0 * rib).max(0.0)
        + mesa * (60.0 + 170.0 * top);
    let grain = fbm2(SEED ^ 47, p / 21_000.0, 3, 2.1, 0.6);
    let soft = plain * (1.8 * grain - 0.15 * chain - 0.20 * knob)
        + storm * (0.5 * grain - 6.0 * rib)
        + mesa * (0.6 * grain + 0.7 - 0.4 * top - 2.6 * margin);
    Hills {
        lift: lift * cut,
        cut,
        level: mesa * smoothstep(0.05, 0.10, table) * open,
        soft: soft * cut,
    }
}

fn build_fields(g: &Grid, coast: Coast, c: &TerrainControls) -> Fields {
    let sink: Vec<u8> = coast
        .surface
        .iter()
        .map(|s| (*s != Surface::Land) as u8)
        .collect();
    let dist = coast_distance_km(g, &sink);
    let mask = |f: &dyn Fn(Surface) -> bool| -> Vec<u8> {
        coast.surface.iter().map(|s| f(*s) as u8).collect()
    };
    // Lakes stand at their own level; only the sea and the Purelake pull the land down to zero.
    let low = coast_distance_km(g, &mask(&|s| matches!(s, Surface::Sea | Surface::Purelake)));
    let lake = coast_distance_km(g, &mask(&|s| s == Surface::Lake));
    let (edge, half) = range_shape(g, c);
    let drawn = burn_rivers(g, &coast.surface, c);
    let banks: Vec<u8> = drawn.iter().map(|d| d.is_finite() as u8).collect();
    let river = coast_distance_km(g, &banks);
    let sp = &c.shattered;
    let rows: Vec<[f32; 7]> = (0..g.len())
        .into_par_iter()
        .map(|i| {
            if sink[i] != 0 {
                return [0.0, 1.0, M_PLAIN, 0.5, 0.0, 0.0, 0.0];
            }
            let p = g.pos(i);
            let inland = smoothstep(0.0, 420.0, low[i]);
            let off_coast = smoothstep(15.0, 110.0, low[i]);
            // The coastal plain is wide in one place and narrow in the next, and here and there
            // the land meets the sea as a raised headland.
            let vary = (0.5 + 1.2 * fbm2(SEED ^ 26, p / 130_000.0, 3, 2.1, 0.5)).clamp(0.0, 1.0);
            let shore = smoothstep(0.0, 18.0 + 40.0 * vary, low[i]);
            let cliff = smoothstep(0.14, 0.32, fbm2(SEED ^ 27, p / 62_000.0, 3, 2.1, 0.5));
            let head = cliff
                * smoothstep(0.02, 0.20, fbm2(SEED ^ 28, p / 210_000.0, 2, 2.1, 0.5))
                * (1.0 - smoothstep(9.0, 34.0, low[i]));
            let w = soft_disc(p, sp.center, sp.radius_km * 1_050.0, SEED ^ 60);
            let hills_off = 1.0 - soft_disc(p, sp.center, sp.radius_km * 1_260.0, SEED ^ 60);

            // Plains: continental swells, long rolls, and a few isolated uplands.
            let swell = fbm2(SEED ^ 3, p / 520_000.0, 3, 2.1, 0.5);
            let roll = fbm2(SEED ^ 12, p / 150_000.0, 3, 2.1, 0.5);
            let mut plain =
                5.0 + 55.0 * shore + inland * (250.0 + 230.0 * swell) + off_coast * 120.0 * roll;
            if lake[i] < 90.0 {
                let level = lake_level(c, p);
                let rim = level + 5.0 + 0.9 * lake[i];
                plain += (plain.clamp(level + 4.0, rim) - plain) * smoothstep(90.0, 45.0, lake[i]);
            }
            let island = smoothstep(
                0.30,
                0.62,
                fbm2(SEED ^ 13, p / 125_000.0, 4, 2.2, 0.5) + 0.12,
            );
            let upland = off_coast
                * hills_off
                * (0.45
                    * smoothstep(
                        0.45,
                        0.85,
                        ridged_fbm2(SEED ^ 4, p / 460_000.0, 3, 2.1, 0.5),
                    )
                    + island)
                    .min(1.0);

            // Ranges: height climbs from beyond the drawn outline to the medial line. The width
            // of that climb and the outline itself wander, so valleys bite in and spurs run out.
            let (peak, broken) = range_character(c, p);
            let wide = 0.5 + 1.1 * fbm2(SEED ^ 14, p / 240_000.0, 2, 2.0, 0.5);
            let fade = 45.0 + 75.0 * wide.clamp(0.0, 1.0);
            // Near the sea the drawn outline is the outer limit: no foothills beyond it, and the
            // front inside it steepens to fit.
            let room = smoothstep(45.0, 150.0, dist[i]);
            let outer = 6.0 + (fade * 0.42 - 6.0) * room;
            let inner = (fade * 0.75 * (0.5 + 0.5 * room))
                .min(half[i] * 0.95)
                .max(12.0);
            let wander = 52.0 * fbm2(SEED ^ 8, p / 150_000.0, 3, 2.1, 0.55)
                + 34.0 * fbm2(SEED ^ 15, p / 52_000.0, 4, 2.1, 0.55);
            let wander = wander * (half[i] / 120.0).clamp(0.30, 1.0);
            let wander = wander.min(wander * (0.1 + 0.9 * room));
            let climb = ((edge[i] + wander + outer) / (inner + outer)).clamp(0.0, 1.0);
            // Crest chains with basins and cols between them; separate massifs along the range.
            let chain = ridged_fbm2(SEED ^ 5, p / 115_000.0, 4, 2.0, 0.55);
            let massif = (0.5 + 1.0 * fbm2(SEED ^ 11, p / 230_000.0, 2, 2.0, 0.5)).clamp(0.0, 1.0);
            // A narrow range is one continuous crest; only broad ones hold basins.
            let narrow = 1.0 - smoothstep(60.0, 125.0, half[i]);
            let along = 0.60 * (chain + (0.62 - chain) * 0.6 * narrow) + 0.40 * massif;
            // Hill country: many small groups instead of a few long crests.
            let knots = ridged_fbm2(SEED ^ 20, p / 58_000.0, 3, 2.1, 0.55);
            let group = smoothstep(
                0.28,
                0.60,
                ridged_fbm2(SEED ^ 21, p / 120_000.0, 3, 2.1, 0.55),
            );
            let along = along + (0.03 + (0.12 + 1.15 * group) * knots - along) * broken;
            let body = climb.powf(1.10 + 0.35 * room);
            // Outlying hills in front of the range.
            let outlier = smoothstep(
                0.52,
                0.80,
                ridged_fbm2(SEED ^ 16, p / 64_000.0, 2, 2.0, 0.5),
            ) * (1.0 - climb)
                * smoothstep(-95.0, -20.0, edge[i] + wander)
                * room;
            // Where the map draws mountains right down to the water, a minority plunge into it;
            // elsewhere a strip of low ground runs in front of them.
            let strip = 3.0 * (1.0 - cliff);
            let wide = 5.0 + 24.0 * vary * (1.0 - cliff);
            let front = smoothstep(strip, strip + wide, dist[i]);
            let share =
                (body * (0.14 + 0.78 * along) + 0.07 * outlier + 0.03 * climb) * hills_off * front;
            let range = share * peak;
            let rough = smoothstep(0.02, 0.36, share) * smoothstep(50.0, 500.0, range);

            // Country dissected by shallow valleys alternates with open flats.
            let cut = smoothstep(-0.25, 0.35, fbm2(SEED ^ 17, p / 170_000.0, 3, 2.1, 0.5));
            // Hills stand back from large rivers, lakes and the sea.
            let open = (0.25 + 0.75 * smoothstep(2.0, 15.0, river[i] + 8.0 * vary - 4.0))
                * (0.15 + 0.85 * smoothstep(4.0, 38.0, low[i]))
                * smoothstep(2.0, 24.0, lake[i])
                * hills_off;
            let hill = hills(p, country(c, p), open * (1.0 - rough));
            let mut elev =
                plain + upland * 190.0 + range + head * (60.0 + 110.0 * vary) + hill.lift;
            let mut m = M_PLAIN + 0.05 * cut + 0.08 * upland;
            m += (M_HILLS - m).max(0.0) * hill.cut;
            m += (M_MOUNTAIN - m) * rough;
            let mut cap = 0.026
                + 0.015 * cut
                + 0.045 * upland
                + 0.068 * hill.cut
                + 0.62 * rough.powf(1.5)
                + 0.10 * head;
            cap += (0.012 - cap).min(0.0) * hill.level * (1.0 - rough);
            let mut flat = |w: f32, relief: f32, level: Option<f32>| {
                m += (0.06 - m) * w;
                cap += (relief / 9_000.0 - cap) * w;
                elev += (level.unwrap_or(plain) - elev) * w;
            };
            for (n, pl) in c.plains.iter().enumerate() {
                let w = soft_disc(p, pl.center, pl.radius_km * 1e3, SEED ^ (70 + n as u64));
                let w = if pl.level_m.is_some() {
                    w
                } else {
                    w * (1.0 - rough)
                };
                flat(w, pl.relief_m, pl.level_m);
            }
            flat(
                w,
                sp.relief_m,
                Some(sp.elevation_m * smoothstep(-10.0, 60.0, dist[i])),
            );

            let grain = u64_to_f32(hash2(SEED ^ 6, i as i64, g.dx as i64)) - 0.5;
            let lith =
                (fbm2(SEED ^ 7, p / 200_000.0, 5, 2.3, 0.65) * 1.6 + grain + hill.soft).exp();
            // Same incision at 2,000 km2 whatever the exponent.
            let crest = (edge[i] / half[i].max(10.0)).clamp(0.0, 1.0);
            let divide = 0.6 * range + 1.4 * peak * crest * (1.0 - 0.85 * broken) * hills_off;
            [
                elev.max(3.0),
                lith * 2_000f32.powf(0.45 - m),
                m,
                cap,
                divide,
                rough,
                HEAD_KM2 * hill.cut,
            ]
        })
        .collect();
    let mut rows = rows;
    for (r, d) in rows.iter_mut().zip(&drawn) {
        // A long drawn river keeps a gentle grade in the plains; otherwise it ends up perched
        // above country that drains to the sea by a shorter way.
        if d.is_finite() {
            r[1] *= 1.0 + 9.0 * (1.0 - r[5]);
        }
    }
    let col = |k: usize| rows.iter().map(|r| r[k]).collect::<Vec<f32>>();
    Fields {
        target: col(0),
        k: col(1),
        m: col(2),
        cap: col(3),
        divide: col(4),
        head: col(6),
        drawn,
        level: coast.level,
        shore: coast.shore,
        surface: coast.surface,
        sink,
    }
}

/// Level at which water bodies enter the flood. Inland water sits above every ocean-bound drawn
/// river so an outlet river is not captured by the lake it leaves.
fn sink_level(s: Surface) -> f32 {
    match s {
        Surface::Land | Surface::Sea => 0.0,
        Surface::Purelake | Surface::Lake => 4.0,
    }
}

/// Rasterise drawn rivers into 8-connected chains whose routing level rises from the mouth.
fn burn_rivers(g: &Grid, surface: &[Surface], c: &TerrainControls) -> Vec<f32> {
    const RISE: f32 = 0.002;
    let mut lvl = vec![f32::NAN; g.len()];
    for r in &c.rivers {
        let mut chain: Vec<usize> = Vec::new();
        for s in r.points_km.windows(2) {
            let (a, b) = (s[0] * 1e3, s[1] * 1e3);
            let n = (a.distance(b) / (g.dx * 0.4)).ceil().max(1.0) as usize;
            for k in 0..=n {
                let i = g.node(a.lerp(b, k as f64 / n as f64));
                if chain.last() == Some(&i) {
                    continue;
                }
                // Drop staircase corners: flow would cut across them and leave a one-node stub
                // that still claims a drawn river's drainage.
                if let [.., before, _] = chain[..]
                    && (0..8).any(|k| neighbour(g, before, k) == Some(i))
                {
                    chain.pop();
                }
                chain.push(i);
            }
        }
        // Start at the last wet node (mouths are often drawn slightly offshore).
        let half = chain.len() / 2;
        let wet = chain[..half]
            .iter()
            .rposition(|i| surface[*i] != Surface::Land);
        let chain = &chain[wet.map_or(0, |k| k + 1)..];
        let Some(first) = chain.first() else { continue };
        let mut z = match wet {
            Some(_) => (0..8)
                .filter_map(|k| neighbour(g, *first, k))
                .fold(4.0f32, |a, j| match surface[j] {
                    Surface::Land => a,
                    s => a.min(sink_level(s)),
                }),
            None if lvl[*first].is_finite() => lvl[*first],
            None => 0.0,
        };
        for &i in chain {
            if surface[i] != Surface::Land {
                break;
            }
            if lvl[i].is_finite() {
                z = lvl[i];
                continue;
            }
            z += RISE;
            lvl[i] = z;
        }
    }
    lvl
}

/// Moisture carried west by highstorms: windward slopes rain out, lee sides starve.
fn orographic_runoff(g: &Grid, z: &[f32], sink: &[u8]) -> Vec<f32> {
    let mut out = vec![0.0f32; g.len()];
    let km = (g.dx * 1e-3) as f32;
    out.par_chunks_mut(g.w).enumerate().for_each(|(y, row)| {
        let mut q = 1.0f32;
        for x in (0..g.w).rev() {
            let i = y * g.w + x;
            if sink[i] != 0 {
                q += (1.0 - q) * (km / 250.0).min(1.0);
                row[x] = 1.0;
                continue;
            }
            let rise = if x + 1 < g.w {
                (z[i] - z[i + 1].max(0.0)).max(0.0)
            } else {
                0.0
            };
            let rain = q * (km / 1_500.0 + rise / 5_500.0);
            q = (q - rain * 0.8).max(0.15);
            row[x] = (0.35 + rain / km * 700.0).min(3.0);
        }
    });
    g.blur(&out, sink, 20_000.0)
}

/// Frozen sub-cell offset used only for routing distances; breaks lattice alignment.
fn jitter(i: usize, salt: u64) -> (f32, f32) {
    let h = hash2(SEED ^ 0xA7 ^ salt, i as i64, 3);
    let f = |v: u64| ((v & 0xffff) as f32 / 65_535.0 - 0.5) * 0.8;
    (f(h), f(h >> 16))
}

fn node_dist(g: &Grid, i: usize, j: usize, salt: u64) -> f32 {
    let (a, b) = (jitter(i, salt), jitter(j, salt));
    let dx = (j % g.w) as f32 - (i % g.w) as f32 + b.0 - a.0;
    let dy = (j / g.w) as f32 - (i / g.w) as f32 + b.1 - a.1;
    dx.hypot(dy).max(0.4)
}

struct Flow {
    /// Land nodes, every node after its receiver.
    order: Vec<u32>,
    recv: Vec<u32>,
}

/// Priority flood, then steepest descent on the filled surface. Drawn rivers are pre-carved.
fn route(g: &Grid, z: &[f32], f: &Fields, salt: u64) -> Flow {
    let n = g.len();
    let mut fill = vec![f32::MAX; n];
    let mut heap: BinaryHeap<Reverse<u64>> = BinaryHeap::with_capacity(n / 8);
    let mut order = Vec::with_capacity(n);
    let key = |z: f32, i: usize| Reverse(((z.max(0.0).to_bits() as u64) << 32) | i as u64);
    // Everything that is not a drawn river floods above every drawn-river level.
    let ground = |i: usize| {
        if f.drawn[i].is_finite() {
            f.drawn[i]
        } else {
            z[i].max(0.0) + 8.0 + f.divide[i]
        }
    };
    for (i, level) in fill.iter_mut().enumerate() {
        if f.sink[i] != 0 {
            *level = sink_level(f.surface[i]);
            if (0..8).any(|k| neighbour(g, i, k).is_some_and(|j| f.sink[j] == 0)) {
                heap.push(key(*level, i));
            }
        }
    }
    while let Some(Reverse(k)) = heap.pop() {
        let i = (k & 0xffff_ffff) as usize;
        if f.sink[i] == 0 {
            order.push(i as u32);
        }
        for d in 0..8 {
            if let Some(j) = neighbour(g, i, d)
                && fill[j] == f32::MAX
            {
                fill[j] = ground(j).max(fill[i] + 0.001);
                heap.push(key(fill[j], j));
            }
        }
    }
    let recv = (0..n)
        .into_par_iter()
        .map(|i| {
            let (mut best, mut bs) = (i, 0.0f32);
            if f.sink[i] == 0 {
                for d in 0..8 {
                    if let Some(j) = neighbour(g, i, d)
                        && fill[j] < fill[i]
                    {
                        // Random preference per link: on an even slope the path then follows the
                        // true aspect on average instead of locking to one of eight headings.
                        let r = hash2(SEED ^ 0xB3 ^ salt, i as i64, d as i64) & 0xffff;
                        let s = (fill[i] - fill[j]) / node_dist(g, i, j, salt)
                            * (0.72 + 0.56 * r as f32 / 65_535.0);
                        if s > bs {
                            (best, bs) = (j, s);
                        }
                    }
                }
            }
            best as u32
        })
        .collect();
    Flow { order, recv }
}

/// Upstream area in km2 weighted by `runoff`; drawn rivers never fall below a floor.
fn drainage(g: &Grid, fl: &Flow, f: &Fields, runoff: Option<&[f32]>) -> Vec<f32> {
    let c = (g.dx * g.dx * 1e-6) as f32;
    let mut a: Vec<f32> = (0..g.len())
        .map(|i| c * runoff.map_or(1.0, |r| r[i]))
        .collect();
    for &i in fl.order.iter().rev() {
        let i = i as usize;
        if f.drawn[i].is_finite() {
            a[i] = a[i].max(DRAWN_AREA_KM2);
        }
        a[fl.recv[i] as usize] += a[i];
    }
    a
}

/// One implicit (Braun-Willett, n = 1) step: uplift, incision, slope cap, hillslope diffusion.
fn step(g: &Grid, z: &mut Vec<f32>, up: &[f32], f: &Fields, env: &Env, dt: f32, salt: u64) {
    let fl = route(g, z, f, salt);
    let a = drainage(g, &fl, f, Some(&env.runoff));
    let km = (g.dx * 1e-3) as f32;
    let fac: Vec<f32> = (0..g.len())
        .into_par_iter()
        .map(|i| {
            if f.sink[i] != 0 {
                return 0.0;
            }
            // Storm-facing slopes are stripped to hard rock and stand steep; lee slopes carry soft
            // crem and relax to gentle ramps.
            let x = i % g.w;
            let (e, w) = (
                if x + 1 < g.w { i + 1 } else { i },
                if x > 0 { i - 1 } else { i },
            );
            let facing = ((z[w] - z[e]) / (2.0 * km * 40.0)).clamp(-1.0, 1.0);
            f.k[i]
                * (-0.75 * env.storm[i] * facing).exp()
                * a[i].powf(f.m[i])
                * (a[i] / (a[i] + f.head[i]))
        })
        .collect();
    for &i in &fl.order {
        let i = i as usize;
        let r = fl.recv[i] as usize;
        let l = km * node_dist(g, i, r, salt);
        let ff = dt * fac[i] / l;
        let base = z[r].max(0.0);
        let zi = (z[i] + up[i] * dt + ff * base) / (1.0 + ff);
        z[i] = zi.clamp(base, base + f.cap[i] * l * 1_000.0).max(1.0);
    }
    let src = z.clone();
    z.par_iter_mut().enumerate().for_each(|(i, v)| {
        let (x, y) = (i % g.w, i / g.w);
        if f.sink[i] == 0 && x > 0 && y > 0 && x + 1 < g.w && y + 1 < g.h {
            let at = |j: usize| src[j].max(0.0);
            let lap = (at(i - 1) + at(i + 1) + at(i - g.w) + at(i + g.w)) * 0.25 - src[i];
            let lee = ((at(i + 1) - at(i - 1)) / (2.0 * km * 60.0)).clamp(0.0, 1.0);
            let hill = 1.0 - smoothstep(60.0, 600.0, a[i]);
            *v += (0.05 + 0.25 * lee * env.storm[i]) * lap * hill;
        }
    });
}

struct Env {
    runoff: Vec<f32>,
    storm: Vec<f32>,
}

/// Solve the continent down to `dx_final` metres. `coast` supplies water bodies for each grid.
pub fn solve(c: &TerrainControls, dx_final: f64, coast: impl Fn(&Grid) -> Coast) -> BaseMap {
    let mut prev: Option<(Grid, Vec<f32>, Vec<f32>)> = None;
    let mut dx = dx_final * 4.0;
    loop {
        let g = Grid::new(dx);
        let f = build_fields(&g, coast(&g), c);
        let (mut z, mut up): (Vec<f32>, Vec<f32>) = (0..g.len())
            .into_par_iter()
            .map(|i| {
                if f.sink[i] != 0 {
                    let z = match f.surface[i] {
                        Surface::Purelake => PURELAKE_BED_Z,
                        Surface::Lake => f.level[i],
                        _ => 0.0,
                    };
                    return (z, 0.0);
                }
                let j = u64_to_f32(hash2(SEED ^ 9, i as i64, dx as i64)) - 0.5;
                match &prev {
                    None => (f.target[i] * (0.6 + 0.2 * j), f.target[i] / 8.0),
                    Some((pg, pz, pu)) => {
                        // Shear the coarse solution so its lattice-aligned valleys do not survive.
                        let p = g.pos(i);
                        let bend = |k: u64, wl: f64| fbm2(SEED ^ k, p / (pg.dx * wl), 2, 2.0, 0.6);
                        let p = p + DVec2::new(bend(18, 5.0) as f64, bend(19, 5.0) as f64)
                            * pg.dx
                            * 2.2;
                        let z = pg.bilinear(pz, p).max(3.0) * (1.0 + 0.06 * j);
                        (z, pg.bilinear(pu, p).max(0.1))
                    }
                }
            })
            .unzip();
        let (rounds, per) = match &prev {
            None => (16, 6),
            Some(_) if dx > dx_final => (5, 5),
            Some(_) => (3, 4),
        };
        let want = g.blur(&f.target, &f.sink, 18_000.0);
        for r in 0..rounds {
            let env = Env {
                runoff: orographic_runoff(&g, &z, &f.sink),
                storm: storm_energy(&g, &z, &f.sink),
            };
            for _ in 0..per {
                step(&g, &mut z, &up, &f, &env, 3.0, dx as u64);
            }
            if r + 1 < rounds {
                // Scale uplift so the regional mean follows the target.
                let have = g.blur(&z, &f.sink, 18_000.0);
                up.par_iter_mut().enumerate().for_each(|(i, v)| {
                    if f.sink[i] == 0 {
                        *v *= (want[i] / have[i].max(5.0)).clamp(0.5, 2.0).powf(0.8);
                        *v = v.clamp(0.05, 4_000.0);
                    }
                });
            }
        }
        if dx <= dx_final {
            return finish(&g, z, f);
        }
        prev = Some((g, z, up));
        dx *= 0.5;
    }
}

/// Make every flow path non-increasing and pull out the river network.
fn finish(g: &Grid, mut z: Vec<f32>, f: Fields) -> BaseMap {
    let fl = route(g, &z, &f, g.dx as u64);
    let a = drainage(g, &fl, &f, None);
    for &i in &fl.order {
        let (i, r) = (i as usize, fl.recv[i as usize] as usize);
        z[i] = z[i].max(z[r].max(0.0) + 0.05).max(1.0);
    }
    // A river leaving a lake starts below the lake's surface.
    for i in 0..g.len() {
        let lake = (0..8)
            .filter_map(|k| neighbour(g, i, k))
            .find(|j| f.surface[*j] == Surface::Lake);
        if let Some(l) = lake
            && f.sink[i] == 0
            && f.drawn[i] < sink_level(Surface::Lake)
        {
            let (mut at, mut top) = (i, z[l] - 0.2);
            while f.sink[at] == 0 {
                z[at] = z[at].min(top).max(1.0);
                top = z[at] - 0.02;
                at = fl.recv[at] as usize;
            }
        }
    }
    let river = |i: usize| f.sink[i] == 0 && a[i] >= RIVER_AREA_KM2;
    let mut donor = vec![u32::MAX; g.len()];
    for &i in &fl.order {
        let r = fl.recv[i as usize] as usize;
        // The drawn branch stays the main stem at a confluence, then the larger catchment.
        let rank = |n: u32| (f.drawn[n as usize].is_finite(), a[n as usize]);
        if river(i as usize) && (donor[r] == u32::MAX || rank(donor[r]) < rank(i)) {
            donor[r] = i;
        }
    }
    // A stem starts at any river node its receiver did not pick as main donor, or at the coast.
    let mut rivers: Vec<BaseRiver> = Vec::new();
    for &i in &fl.order {
        let i = i as usize;
        let r = fl.recv[i] as usize;
        if !river(i) || (f.sink[r] == 0 && donor[r] as usize == i) {
            continue;
        }
        let mut nodes = vec![r as u32, i as u32];
        let mut area_km2 = vec![a[i], a[i]];
        let mut at = i;
        while donor[at] != u32::MAX {
            at = donor[at] as usize;
            nodes.push(at as u32);
            area_km2.push(a[at]);
        }
        nodes.reverse();
        area_km2.reverse();
        let own = &nodes[..nodes.len() - 1];
        let drawn = own
            .iter()
            .filter(|n| f.drawn[**n as usize].is_finite())
            .count();
        rivers.push(BaseRiver {
            drawn: drawn * 3 > own.len() || drawn >= 8,
            nodes,
            area_km2,
        });
    }
    rivers.sort_by(|a, b| {
        b.area_km2
            .last()
            .unwrap()
            .total_cmp(a.area_km2.last().unwrap())
    });
    BaseMap {
        grid: *g,
        z,
        shore: f.shore,
        surface: f.surface,
        rivers,
    }
}
