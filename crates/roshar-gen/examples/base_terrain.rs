//! Offline tool for the eroded base terrain (`roshar_gen::base_terrain`).
//!
//!   base_terrain solve OUT_DIR          solve, encode to OUT_DIR/base.rshb, print timings
//!   base_terrain stats OUT_DIR [hills|relief|rivers|places|storm|towns|sites|cost]...   all sections by default
//!   base_terrain raster OUT_DIR [NAME X_KM Y_KM SIZE_KM N]...   raw f32 heights, row 0 = south
//!   base_terrain probe OUT_DIR X_KM Y_KM   print samples around a point
//!   base_terrain continent OUT_DIR      whole map at 2.56 km, before and after, plus river lines
use std::time::Instant;

use glam::DVec2;
use rayon::prelude::*;
use roshar_gen::base_terrain::{BASE_SPACING_M, Coast, Grid, TerrainBase, decode, encode, solve};
use roshar_lore::terrain::{TerrainControls, load_terrain_controls};
use roshar_pack::{WORLD_WIDTH_M, WorldPack};

use roshar_gen::internals::{
    WarpAnchor, filter_warp_anchors, geo_sample_at_scale, hash2, u64_to_f32,
};

struct Ctx {
    out: String,
    world: WorldPack,
    controls: TerrainControls,
}

impl Ctx {
    fn base(&self) -> TerrainBase {
        let bytes = std::fs::read(format!("{}/base.rshb", self.out)).expect("run solve first");
        TerrainBase::new(
            decode(&bytes).unwrap(),
            self.controls
                .plains
                .iter()
                .map(|p| (p.center, p.radius_km))
                .collect(),
            &self.controls.shattered,
        )
    }
    fn write(&self, name: &str, v: &[f32]) {
        let b: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        std::fs::write(format!("{}/{name}.f32", self.out), b).unwrap();
    }
}

/// `(existing, new)` ground height; negative or below the lake level under water.
fn both(
    b: &TerrainBase,
    world: &WorldPack,
    anchors: &[WarpAnchor],
    p: DVec2,
    cell: f32,
) -> (f32, f32) {
    let old = geo_sample_at_scale(world, p, anchors, cell, false).height;
    (old, ground(b, p, cell))
}

/// Rasters mark all water with a height below zero.
fn ground(b: &TerrainBase, p: DVec2, cell: f32) -> f32 {
    let s = b.sample(p, cell);
    if s.water.is_nan() {
        s.height.max(0.71)
    } else {
        (s.height - s.water).min(-0.1)
    }
}

fn window(b: &TerrainBase, w: &WorldPack, c: DVec2, size: f64, n: usize) -> (Vec<f32>, Vec<f32>) {
    let (o, e) = (c - DVec2::splat(size * 0.5), c + DVec2::splat(size * 0.5));
    let anchors = filter_warp_anchors(w, o, e);
    let st = size / n as f64;
    (0..n * n)
        .into_par_iter()
        .map(|i| {
            let p = o + DVec2::new((i % n) as f64 + 0.5, (i / n) as f64 + 0.5) * st;
            both(b, w, &anchors, p, st as f32)
        })
        .unzip()
}

/// `[relief, slope p50, p90, p99]` over dry ground, slopes in degrees.
fn relief(h: &[f32], n: usize, st: f32) -> Option<[f32; 4]> {
    let dry = |i: usize| h[i] > 0.7;
    if (0..h.len()).filter(|i| dry(*i)).count() < n * n / 5 {
        return None;
    }
    let (mut lo, mut hi, mut sl) = (f32::MAX, f32::MIN, Vec::new());
    for y in 1..n - 1 {
        for x in 1..n - 1 {
            let i = y * n + x;
            if [i, i - 1, i + 1, i - n, i + n].iter().all(|i| dry(*i)) {
                (lo, hi) = (lo.min(h[i]), hi.max(h[i]));
                let d = (h[i + 1] - h[i - 1]).hypot(h[i + n] - h[i - n]) / (2.0 * st);
                sl.push(d.atan().to_degrees());
            }
        }
    }
    sl.sort_by(f32::total_cmp);
    let q = |f: f32| {
        sl.get(((sl.len() as f32 - 1.0) * f) as usize)
            .copied()
            .unwrap_or(0.0)
    };
    Some([hi - lo, q(0.5), q(0.9), q(0.99)])
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f32::NAN)
}

const SITES: [(&str, f64, f64); 18] = [
    ("inland Alethkar", 3_950.0, 1_549.0),
    ("north Alethkar", 4_250.0, 1_900.0),
    ("inland Jah Keved", 3_230.0, 1_750.0),
    ("Tu Bayla", 2_800.0, 1_600.0),
    ("Azimir surroundings", 1_937.0, 1_126.0),
    ("Azir interior", 1_900.0, 1_280.0),
    ("Frostlands", 4_000.0, 720.0),
    ("Shinovar valley", 1_080.0, 1_600.0),
    ("mtn Horneater", 3_593.0, 1_580.0),
    ("mtn Urithiru range", 2_480.0, 1_290.0),
    ("mtn Misted", 1_430.0, 1_600.0),
    ("mtn Yulay arm", 1_800.0, 1_600.0),
    ("mtn Rira", 1_900.0, 2_300.0),
    ("mtn SW of Kholinar", 3_950.0, 1_520.0),
    ("Unclaimed Hills", 4_600.0, 1_500.0),
    ("coast Kharbranth", 3_074.0, 790.0),
    ("coast Herdaz", 4_150.0, 2_130.0),
    ("Shattered Plains", 4_430.0, 940.0),
];

fn relief_table(c: &Ctx, b: &TerrainBase) {
    println!("== relief, median of 9 windows of 128x128 samples: existing | new ==");
    println!(
        "{:<20} {:>4} | {:>6} {:>5} {:>5} {:>5} | {:>6} {:>5} {:>5} {:>5}",
        "site", "km", "relief", "s50", "s90", "s99", "relief", "s50", "s90", "s99"
    );
    for (name, x, y) in SITES {
        for size in [1_000.0, 10_000.0, 100_000.0] {
            let sp = if size < 50_000.0 { 21_000.0 } else { 40_000.0 };
            let mut acc: [[Vec<f32>; 4]; 2] = Default::default();
            for k in 0..9 {
                let o = DVec2::new((k % 3 - 1) as f64, (k / 3 - 1) as f64) * sp;
                let (old, new) = window(b, &c.world, DVec2::new(x, y) * 1e3 + o, size, 128);
                for (a, h) in acc.iter_mut().zip([old, new]) {
                    if let Some(s) = relief(&h, 128, (size / 128.0) as f32) {
                        a.iter_mut().zip(s).for_each(|(l, v)| l.push(v));
                    }
                }
            }
            let [o, n] = acc.map(|a| a.map(median));
            println!(
                "{name:<20} {:>4} | {:>6.0} {:>5.1} {:>5.1} {:>5.1} | {:>6.0} {:>5.1} {:>5.1} {:>5.1}",
                size / 1e3,
                o[0],
                o[1],
                o[2],
                o[3],
                n[0],
                n[1],
                n[2],
                n[3]
            );
        }
    }
}

const AREAS: [(&str, f64, f64); 30] = [
    ("Alethkar north", 4_250.0, 1_900.0),
    ("Alethkar centre", 4_110.0, 1_710.0),
    ("Alethkar south", 4_230.0, 1_330.0),
    ("Alethkar west", 3_800.0, 1_330.0),
    ("Jah Keved", 3_300.0, 1_550.0),
    ("Jah Keved west", 3_050.0, 1_750.0),
    ("Jah Keved north", 3_350.0, 1_900.0),
    ("Tu Bayla", 2_840.0, 1_550.0),
    ("Triax", 2_960.0, 1_160.0),
    ("Bavland", 3_330.0, 1_210.0),
    ("Herdaz", 3_850.0, 2_100.0),
    ("Iri", 1_400.0, 2_200.0),
    ("Frostlands", 3_970.0, 700.0),
    ("Frostlands east", 4_350.0, 600.0),
    ("Unclaimed Hills", 4_720.0, 1_360.0),
    ("Unclaimed north", 4_850.0, 1_650.0),
    ("Azir north", 1_950.0, 1_330.0),
    ("Emul (Makabak)", 2_180.0, 910.0),
    ("Tashikk", 1_580.0, 1_110.0),
    ("Shinovar valley", 1_040.0, 1_650.0),
    ("Azimir (authored)", 1_937.0, 1_126.0),
    ("Shattered Plains", 4_430.0, 940.0),
    ("coast Kharbranth", 3_080.0, 800.0),
    ("coast Shinovar", 760.0, 1_700.0),
    ("coast Unclaimed", 4_930.0, 1_480.0),
    ("mtn Horneater", 3_590.0, 1_540.0),
    ("mtn Misted", 1_400.0, 1_600.0),
    ("mtn Urithiru", 2_455.0, 1_270.0),
    ("mtn Rira", 1_965.0, 2_330.0),
    ("mtn Sunmaker", 3_954.0, 1_585.0),
];

/// Relief of the true surface in small windows, which is what a viewer on the ground sees.
fn hills(b: &TerrainBase) {
    const N: usize = 600;
    println!("== max - min in windows tiling a 60 km square sampled at 100 m ==");
    println!(
        "{:<18} | {:>5} {:>5} | {:>5} {:>5} | {:>6} {:>5} {:>5}",
        "area", "5 km", "p90", "10 km", "p90", "flat5%", "s50", "s90"
    );
    for (name, x, y) in AREAS {
        let o = DVec2::new(x - 30.0, y - 30.0) * 1e3;
        let h: Vec<f32> = (0..N * N)
            .into_par_iter()
            .map(|i| {
                let p = o + DVec2::new((i % N) as f64 + 0.5, (i / N) as f64 + 0.5) * 100.0;
                let s = b.sample(p, 100.0);
                if s.water.is_nan() { s.height } else { f32::NAN }
            })
            .collect();
        let rel = |w: usize| {
            let mut v = Vec::new();
            for k in 0..(N / w) * (N / w) {
                let (x0, y0) = (k % (N / w) * w, k / (N / w) * w);
                let cells = (0..w * w).map(|i| h[(y0 + i / w) * N + x0 + i % w]);
                let dry: Vec<f32> = cells.filter(|z| !z.is_nan()).collect();
                if dry.len() * 2 > w * w {
                    let f = |a: (f32, f32), z: &f32| (a.0.min(*z), a.1.max(*z));
                    let (lo, hi) = dry.iter().fold((f32::MAX, f32::MIN), f);
                    v.push(hi - lo);
                }
            }
            v.sort_by(f32::total_cmp);
            v
        };
        let mut slope: Vec<f32> = (0..(N - 1) * N)
            .filter(|i| i % N + 1 < N)
            .map(|i| (h[i + 1] - h[i]).hypot(h[i + N] - h[i]) / 100.0)
            .filter(|s| !s.is_nan())
            .map(|s| s.atan().to_degrees())
            .collect();
        slope.sort_by(f32::total_cmp);
        let q = |v: &[f32], f: f32| v.get((v.len() as f32 * f) as usize).copied().unwrap_or(0.0);
        let (a, c) = (rel(50), rel(100));
        let flat = a.iter().filter(|r| **r < 40.0).count() * 100 / a.len().max(1);
        println!(
            "{name:<18} | {:>5.0} {:>5.0} | {:>5.0} {:>5.0} | {flat:>6} {:>5.1} {:>5.1}",
            q(&a, 0.5),
            q(&a, 0.9),
            q(&c, 0.5),
            q(&c, 0.9),
            q(&slope, 0.5),
            q(&slope, 0.9)
        );
    }
}

fn river_check(c: &Ctx, b: &TerrainBase) {
    println!("\n== rivers ==");
    let g = b.map.grid;
    let up = b
        .map
        .rivers
        .iter()
        .flat_map(|r| r.nodes.windows(2))
        .filter(|n| b.map.z[n[1] as usize].max(0.0) > b.map.z[n[0] as usize]);
    println!("decoded node heights rising downstream: {}", up.count());
    let lines = b.river_lines();
    let (mut n, mut rises, mut dry, mut under) = (0u32, 0u32, Vec::new(), 0u32);
    for l in &lines {
        rises += l.levels.windows(2).filter(|w| w[1] > w[0]).count() as u32;
        for (p, z) in l.points.iter().zip(&l.levels) {
            if *z > 3.0 {
                let h = b.height(*p, 10.0);
                n += 1;
                under += (h > *z) as u32;
                dry.push(h - z);
            }
        }
    }
    println!(
        "{} stems ({} following drawn rivers), {} vertices; levels rising downstream {rises}; bed above water at {under}/{n}; median bed-water {:.1} m",
        lines.len(),
        lines.iter().filter(|l| l.drawn).count(),
        n,
        median(dry)
    );
    // Distance from every drawn-river point to the nearest solved river.
    let pts: Vec<DVec2> = lines
        .iter()
        .flat_map(|l| l.points.iter().copied())
        .collect();
    let mut worst = Vec::new();
    for r in &c.controls.rivers {
        let mut d: Vec<f32> = r
            .points_km
            .iter()
            .filter(|p| b.map.z[g.node(**p * 1e3)] > 1.0)
            .map(|p| {
                pts.iter()
                    .map(|q| q.distance(*p * 1e3) as f32)
                    .fold(f32::MAX, f32::min)
                    / 1e3
            })
            .collect();
        d.sort_by(f32::total_cmp);
        if let Some(m) = d.last() {
            worst.push((*m, d[d.len() / 2], r.name.clone()));
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!(
        "drawn river -> solved river: median {:.1} km; worst (max km, median km):",
        median(worst.iter().map(|w| w.1).collect())
    );
    worst
        .iter()
        .take(6)
        .for_each(|w| println!("   {:<26} {:>6.1} {:>6.1}", w.2, w.0, w.1));
}

/// Land or water and distance to the shore, finished ground against the base terrain.
fn places(c: &Ctx, b: &TerrainBase) {
    println!("\n== places: distance to the shore, km (negative = in water), existing | new ==");
    let old = |p: DVec2| {
        let anchors = filter_warp_anchors(&c.world, p, p);
        let s = geo_sample_at_scale(&c.world, p, &anchors, 200.0, false);
        !(s.is_water || s.height <= 0.0 || s.macro_sample.purelake_w > 0.5)
    };
    let new = |p: DVec2| b.sample(p, 200.0).water.is_nan();
    let reach = |p: DVec2, land: &dyn Fn(DVec2) -> bool| {
        let here = land(p);
        let ring = |r: f64| {
            let n = (r * 4.0).clamp(16.0, 96.0) as i32;
            (0..n).any(|k| {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                land(p + DVec2::from_angle(a) * r * 1e3) != here
            })
        };
        let mut r = 0.5;
        while r < 150.0 && !ring(r) {
            r *= 1.08;
        }
        if here { r } else { -r }
    };
    let mut list: Vec<(String, DVec2)> = Vec::new();
    for s in &c.world.settlements {
        list.push((format!("town {}", s.name), s.pos));
    }
    for s in &c.world.spots {
        list.push((format!("spot {}", s.name), s.center));
    }
    for r in &c.world.rivers {
        list.push((format!("river start {}", r.name), r.points[0]));
        list.push((format!("river end {}", r.name), *r.points.last().unwrap()));
    }
    for (n, p) in list {
        let (a, z) = (reach(p, &old), reach(p, &new));
        if a * z < 0.0 || ((a - z).abs() > 6.0 && a.min(z) < 40.0) {
            println!("{n:<52} {a:>7.1} {z:>7.1}");
        }
    }
    for r in &c.world.roads {
        let (mut length, mut was, mut wet) = (0.0, 0.0, 0.0);
        for w in r.points.windows(2) {
            let len = w[0].distance(w[1]);
            let k = (len / 100.0).ceil().max(1.0) as i32;
            let km = len * 1e-3 / k as f64;
            for i in 0..k {
                let p = w[0].lerp(w[1], (i as f64 + 0.5) / k as f64);
                length += km;
                if !old(p) {
                    was += km;
                }
                if !new(p) {
                    wet += km;
                }
            }
        }
        if wet > 0.0 {
            println!(
                "road {:<47} {length:.1} km: {was:.2} km in water before, {wet:.2} km now",
                r.name
            );
        }
    }
}

fn asymmetry(b: &TerrainBase) {
    println!("\n== storm asymmetry: mean |dz/dx| and roughness, east-facing vs west-facing ==");
    println!("(roughness = rms height minus the mean of its 4 neighbours at the same spacing)");
    for (name, x, y, half) in [
        ("east coast", 4_700.0, 1_400.0, 110.0),
        ("Unclaimed Hills", 4_550.0, 1_560.0, 110.0),
        ("Horneater", 3_590.0, 1_600.0, 80.0),
        ("Tower range", 2_500.0, 1_310.0, 90.0),
        ("Misted Mountains", 1_430.0, 1_600.0, 90.0),
        ("Shinovar valley", 1_050.0, 1_600.0, 70.0),
    ] {
        print!("{name:<18}");
        for cell in [20.0f64, 100.0, 500.0, 2_500.0] {
            let v: Vec<(f32, f32)> = (0..24_000i64)
                .into_par_iter()
                .filter_map(|i| {
                    let r = |k| (u64_to_f32(hash2(91, i, k)) as f64 - 0.5) * 2_000.0 * half;
                    let p = DVec2::new(x, y) * 1e3 + DVec2::new(r(1), r(2));
                    let at = |a: f64, c: f64| b.height(p + DVec2::new(a, c) * cell, cell as f32);
                    let (e, w, m) = (at(1.0, 0.0), at(-1.0, 0.0), at(0.0, 0.0));
                    let s = (e - w) / (2.0 * cell as f32);
                    let rough = (e + w + at(0.0, 1.0) + at(0.0, -1.0)) * 0.25 - m;
                    (m > 5.0 && s.abs() > 0.01).then_some((s, rough))
                })
                .collect();
            let side = |east: bool| {
                let k: Vec<_> = v.iter().filter(|v| (v.0 < 0.0) == east).collect();
                let n = k.len().max(1) as f32;
                let s = k.iter().map(|v| v.0.abs()).sum::<f32>() / n;
                (s, (k.iter().map(|v| v.1 * v.1).sum::<f32>() / n).sqrt())
            };
            let (e, w) = (side(true), side(false));
            print!(
                " | {cell:>5} m: {:>4.1}% {:>4.1}% x{:.2} rough x{:.2}",
                e.0 * 100.0,
                w.0 * 100.0,
                e.0 / w.0,
                e.1 / w.1
            );
        }
        println!();
    }
}

fn settlements(c: &Ctx, b: &TerrainBase) {
    println!("\n== settlements on the new ground (1.5 km window at 20 m) ==");
    println!(
        "{:<34} {:>6} {:>6} {:>6} {:>5} {:>5}  note",
        "name", "old z", "new z", "relief", "s50", "s90"
    );
    for s in &c.world.settlements {
        let (o, n) = window(b, &c.world, s.pos, 1_500.0, 75);
        let mid = 37 * 75 + 37;
        let Some(r) = relief(&n, 75, 20.0) else {
            println!(
                "{:<34} {:>6.0} {:>6.0}   mostly water",
                s.name, o[mid], n[mid]
            );
            continue;
        };
        let t = b.sample(s.pos, 20.0);
        let mut note = String::new();
        if r[1] > 12.0 {
            note += "STEEP ";
        } else if r[2] > 14.0 {
            note += "partly steep ";
        }
        if t.river_m < t.river_width * 0.5 + 60.0 {
            note += "IN RIVER ";
        }
        if t.chasm > 0.5 {
            note += "IN CHASM ";
        }
        println!(
            "{:<34} {:>6.0} {:>6.0} {:>6.0} {:>5.1} {:>5.1}  {note}",
            s.name, o[mid], n[mid], r[0], r[1], r[2]
        );
    }
}

/// For every settlement on slopes above 8 degrees, the closest gentle ground.
fn sites(c: &Ctx, b: &TerrainBase) {
    println!("\n== gentle ground near settlements on slopes above 8 degrees ==");
    let look = |p: DVec2| {
        let h: Vec<f32> = (0..75 * 75)
            .map(|i| {
                let o = DVec2::new((i % 75) as f64 - 37.0, (i / 75) as f64 - 37.0);
                ground(b, p + o * 20.0, 20.0)
            })
            .collect();
        let wet = h.iter().filter(|z| **z < 0.7).count();
        relief(&h, 75, 20.0).map(|r| (r, wet))
    };
    for s in &c.world.settlements {
        // Match the 20 m samples in the towns table, including narrow valleys.
        let Some((here, _)) = look(s.pos) else {
            continue;
        };
        if here[1] <= 8.0 {
            continue;
        }
        let mut near: Vec<(i32, DVec2)> = (-30..=30)
            .flat_map(|y| (-30..=30).map(move |x| (x * x + y * y, DVec2::new(x as f64, y as f64))))
            .filter(|v| v.0 <= 900)
            .collect();
        near.sort_by_key(|v| v.0);
        let best = near.par_iter().find_first(|v| {
            let p = s.pos + v.1 * 700.0;
            let t = b.sample(p, 40.0);
            t.river_m > t.river_width + 700.0
                && look(p).is_some_and(|(r, wet)| wet == 0 && r[1] < 4.5 && r[2] < 9.0)
        });
        match best {
            Some(v) => {
                let p = s.pos + v.1 * 700.0;
                let r = look(p).map_or([0.0; 4], |r| r.0);
                println!(
                    "{:<28} s50 {:>4.1} at [{:.0}, {:.0}] -> s50 {:.1} s90 {:.1} at [{:.0}, {:.0}], {:.1} km away",
                    s.name,
                    here[1],
                    s.pos.x,
                    s.pos.y,
                    r[1],
                    r[2],
                    p.x,
                    p.y,
                    v.1.length() * 0.7
                );
            }
            None => println!("{:<28} s50 {:>4.1}: none within 21 km", s.name, here[1]),
        }
    }
}

fn cost(c: &Ctx, b: &TerrainBase) {
    println!("\n== single-thread cost, ns per sample: new | existing ==");
    for (name, x, y) in [
        ("Horneater", 3_593.0, 1_580.0),
        ("east coast", 4_700.0, 1_400.0),
        ("Shattered Plains", 4_480.0, 940.0),
    ] {
        let p0 = DVec2::new(x, y) * 1e3;
        let anchors = filter_warp_anchors(&c.world, p0, p0);
        print!("{name:<17}");
        for cell in [2_560.0f64, 640.0, 160.0, 40.0, 5.0] {
            let n = 30_000usize;
            let p =
                |i: usize| p0 + DVec2::new((i % 173) as f64, (i / 173) as f64) * cell.min(400.0);
            let t = Instant::now();
            let mut s: f32 = (0..n).map(|i| b.height(p(i), cell as f32)).sum();
            let a = t.elapsed().as_nanos() / n as u128;
            let t = Instant::now();
            s += (0..n)
                .map(|i| geo_sample_at_scale(&c.world, p(i), &anchors, cell as f32, false).height)
                .sum::<f32>();
            print!(
                " | {cell} m: {a} {}{}",
                t.elapsed().as_nanos() / n as u128,
                if s.is_nan() { "!" } else { "" }
            );
        }
        println!();
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let world = roshar_pack::codec::decode_world(
        &std::fs::read("world/build/roshar.world").expect("build the world pack first"),
    )
    .unwrap();
    let c = Ctx {
        out: a[2].clone(),
        world,
        controls: load_terrain_controls("world".as_ref()).unwrap(),
    };
    let num = |i: usize| a[i].parse::<f64>().unwrap();
    match a[1].as_str() {
        "solve" => {
            let t = Instant::now();
            let map = solve(&c.controls, BASE_SPACING_M, |g| {
                Coast::traced(&c.controls, g)
            });
            println!(
                "solve {:.1} s on {} threads",
                t.elapsed().as_secs_f64(),
                rayon::current_num_threads()
            );
            let t = Instant::now();
            let bytes = encode(&map);
            println!(
                "encoded {} bytes ({:.0} KiB) in {:.2} s",
                bytes.len(),
                bytes.len() as f64 / 1024.0,
                t.elapsed().as_secs_f64()
            );
            let peak = map.z.iter().fold(0.0f32, |a, v| a.max(*v));
            println!("{} river stems, highest node {peak:.0} m", map.rivers.len());
            std::fs::write(format!("{}/base.rshb", c.out), bytes).unwrap();
            let t = Instant::now();
            c.base();
            println!(
                "decode + derived fields {:.0} ms",
                t.elapsed().as_secs_f64() * 1e3
            );
        }
        "stats" => {
            let b = c.base();
            let want = |n: &str| a.len() < 4 || a[3..].iter().any(|v| v == n);
            if want("hills") {
                hills(&b);
            }
            if want("relief") {
                relief_table(&c, &b);
            }
            if want("rivers") {
                river_check(&c, &b);
            }
            if want("places") {
                places(&c, &b);
            }
            if want("storm") {
                asymmetry(&b);
            }
            if want("towns") {
                settlements(&c, &b);
            }
            if want("sites") {
                sites(&c, &b);
            }
            if want("cost") {
                cost(&c, &b);
            }
        }
        "probe" => {
            let b = c.base();
            for k in 0..9 {
                let p = DVec2::new(
                    num(3) + (k % 3 - 1) as f64 * 1.3,
                    num(4) + (k / 3 - 1) as f64 * 1.3,
                ) * 1e3;
                println!("{:.1?} {:.2?}", p / 1e3, b.sample(p, 20.0));
            }
        }
        "raster" => {
            let b = c.base();
            for r in a[3..].chunks_exact(5) {
                let v: Vec<f64> = r[1..].iter().map(|v| v.parse().unwrap()).collect();
                let (n, st) = (v[3] as usize, v[2] * 1e3 / v[3]);
                let o = DVec2::new(v[0] - v[2] * 0.5, v[1] - v[2] * 0.5) * 1e3;
                let h: Vec<f32> = (0..n * n)
                    .into_par_iter()
                    .map(|i| {
                        let p = o + DVec2::new((i % n) as f64 + 0.5, (i / n) as f64 + 0.5) * st;
                        ground(&b, p, st as f32)
                    })
                    .collect();
                c.write(&format!("{}_new", r[0]), &h);
            }
        }
        "continent" => {
            let (b, g) = (c.base(), Grid::new(BASE_SPACING_M));
            let (old, new): (Vec<f32>, Vec<f32>) = (0..g.h)
                .into_par_iter()
                .flat_map_iter(|y| {
                    let yy = y as f64 * g.dx;
                    let anchors = filter_warp_anchors(
                        &c.world,
                        DVec2::new(0.0, yy),
                        DVec2::new(WORLD_WIDTH_M, yy),
                    );
                    let (b, w) = (&b, &c.world);
                    (0..g.w).map(move |x| {
                        both(b, w, &anchors, DVec2::new(x as f64 * g.dx, yy), g.dx as f32)
                    })
                })
                .unzip();
            let same = old
                .iter()
                .zip(&new)
                .filter(|(a, b)| (**a > 0.0) == (**b > 0.0))
                .count();
            println!(
                "nodes on the same side of the shore as in the existing world: {same}/{}",
                old.len()
            );
            c.write("continent_old", &old);
            c.write("continent_new", &new);
            let mut s = String::new();
            for l in b.river_lines() {
                s += &format!("{} {}", l.drawn as u8, l.widths.last().unwrap());
                l.points
                    .iter()
                    .for_each(|p| s += &format!(" {:.1},{:.1}", p.x / 1e3, p.y / 1e3));
                s.push('\n');
            }
            std::fs::write(format!("{}/rivers.txt", c.out), s).unwrap();
        }
        _ => panic!("solve | stats | raster | continent"),
    }
}
