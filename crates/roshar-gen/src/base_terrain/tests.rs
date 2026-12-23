use std::path::Path;
use std::sync::OnceLock;

use glam::DVec2;
use roshar_lore::terrain::{TerrainControls, load_terrain_controls};
use roshar_pack::{WORLD_HEIGHT_M, WORLD_WIDTH_M};

use super::*;

fn sampler(map: BaseMap) -> TerrainBase {
    let c = controls();
    let plains = c.plains.iter().map(|p| (p.center, p.radius_km)).collect();
    TerrainBase::new(map, plains, &c.shattered)
}

fn controls() -> TerrainControls {
    load_terrain_controls(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../world")).unwrap()
}

/// One oval continent with an inland lake; no world pack or illustrations needed.
fn oval(g: &Grid) -> Coast {
    let size = DVec2::new(WORLD_WIDTH_M, WORLD_HEIGHT_M);
    let surface: Vec<Surface> = (0..g.len())
        .map(|i| {
            let p = g.pos(i);
            if ((p / size - 0.5) * 2.0).length() > 0.86 {
                Surface::Sea
            } else if p.distance(DVec2::new(4.05e6, 1.2e6)) < 6e4 {
                Surface::Lake
            } else {
                Surface::Land
            }
        })
        .collect();
    let side = |s: &Surface| if *s == Surface::Land { 5.6 } else { -5.6 };
    let level = |s: &Surface| if *s == Surface::Lake { 40.0 } else { 0.0 };
    Coast {
        shore: surface.iter().map(side).collect(),
        level: surface.iter().map(level).collect(),
        surface,
    }
}

fn small_map() -> &'static BaseMap {
    static MAP: OnceLock<BaseMap> = OnceLock::new();
    MAP.get_or_init(|| solve(&controls(), 10_240.0, oval))
}

/// The real coastline at the coarsest useful spacing.
fn traced_map() -> &'static BaseMap {
    static MAP: OnceLock<BaseMap> = OnceLock::new();
    MAP.get_or_init(|| {
        let c = controls();
        solve(&c, 5_120.0, |g| Coast::traced(&c, g))
    })
}

#[test]
fn traced_coast_matches_the_map() {
    use roshar_lore::terrain::Water;
    let c = controls().coast;
    for (name, x, y, want) in [
        ("Shinovar", 1_080.0, 1_600.0, None),
        ("Iri", 1_400.0, 2_250.0, None),
        ("Thaylenah", 3_360.0, 420.0, None),
        ("Aimia", 430.0, 1_120.0, None),
        ("Kadrix", 2_560.0, 2_880.0, None),
        ("a Reshi islet", 2_335.0, 2_485.0, None),
        ("Akak", 4_400.0, 2_310.0, None),
        ("Tarat Sea", 3_100.0, 960.0, Some(Water::Sea)),
        ("Reshi Sea", 2_500.0, 2_200.0, Some(Water::Sea)),
        ("Longbrow's Straits", 3_450.0, 600.0, Some(Water::Sea)),
        ("Shinovar's north bay", 980.0, 2_000.0, Some(Water::Sea)),
        ("Purelake", 2_300.0, 1_690.0, Some(Water::Purelake)),
        ("Alethkar lake", 4_036.0, 1_178.0, Some(Water::Lake)),
        ("Iri lake", 1_589.0, 2_113.0, Some(Water::Lake)),
    ] {
        assert_eq!(c.at(DVec2::new(x, y) * 1e3).1, want, "{name}");
    }
}

#[test]
fn lakes_stand_between_their_rivers() {
    let m = traced_map();
    let g = m.grid;
    let level = controls().lakes[0].level_m;
    let lake = |n: u32| m.surface[n as usize] == Surface::Lake && g.pos(n as usize).x > 3.5e6;
    let inflow = m.rivers.iter().filter(|r| lake(*r.nodes.last().unwrap()));
    let mut n = 0;
    for r in inflow {
        n += 1;
        assert!(m.z[r.nodes[r.nodes.len() - 2] as usize] > level);
    }
    assert!(n >= 1, "no river reaches the lake");
    // The drawn outflow begins beside the lake, below its surface.
    let beside = |n: u32| {
        let near = |a: u32, b: u32| {
            (a % g.w as u32).abs_diff(b % g.w as u32) <= 1
                && (a / g.w as u32).abs_diff(b / g.w as u32) <= 1
        };
        (0..g.len() as u32).any(|k| lake(k) && near(k, n))
    };
    let out = m
        .rivers
        .iter()
        .filter(|r| r.drawn && !lake(*r.nodes.last().unwrap()))
        .any(|r| {
            r.nodes
                .iter()
                .any(|n| m.z[*n as usize] < level && beside(*n))
        });
    assert!(out, "nothing drains the lake");
}

#[test]
fn low_ground_runs_between_the_ranges_and_the_sea() {
    let m = traced_map();
    let mask = controls().mountains;
    let base = sampler(m.clone());
    // Shinovar's ocean coast, where the map draws a green fringe in front of the range.
    let (mut low, mut all) = (0, 0);
    for i in 0..m.z.len() {
        let p = m.grid.pos(i) / 1e3;
        let s = base.sample(m.grid.pos(i), 400.0);
        let coast = (650.0..900.0).contains(&p.x) && (1_300.0..2_200.0).contains(&p.y);
        if coast && (0.0..10_000.0).contains(&s.shore_m) && mask.sample(p * 1e3) < 0.3 {
            all += 1;
            low += (s.height < 150.0) as i32;
        }
    }
    assert!(all > 100 && low * 10 > all * 8, "{low} of {all}");
}

#[test]
fn land_meets_water_at_the_water_level() {
    let base = sampler(traced_map().clone());
    let mut shores = 0;
    for i in 0..60_000 {
        let p = DVec2::new((i % 300) as f64 * 311.0, (i / 300) as f64 * 397.0)
            + DVec2::new(1.23e6, 2.30e6);
        let s = base.sample(p, 20.0);
        assert_eq!(s.water.is_nan(), s.shore_m > 0.0);
        if s.water.is_nan() {
            // River beds may reach sea level at the mouth.
            assert!(
                s.height > 0.0 || s.river_m < s.river_width,
                "dry land below the sea at {p}: {}",
                s.height
            );
        } else {
            assert!(s.height < s.water, "sea bed above water at {p}");
            shores += 1;
        }
    }
    assert!(shores > 2_000);
}

#[test]
fn traced_mask_matches_the_drawn_ranges() {
    let m = controls().mountains;
    let at = |x: f64, y: f64| m.sample(DVec2::new(x, y) * 1e3);
    for (name, x, y) in [
        ("Misted Mountains", 1_430.0, 1_600.0),
        ("Yulay arm", 1_850.0, 1_570.0),
        ("Urithiru", 2_440.0, 1_290.0),
        ("The Valley spur", 2_380.0, 1_080.0),
        ("Rira", 1_850.0, 2_290.0),
        ("Horneater Peaks", 3_580.0, 1_590.0),
        ("SW of Kholinar", 3_950.0, 1_570.0),
        ("Unclaimed Hills", 4_650.0, 1_500.0),
    ] {
        assert!(at(x, y) > 0.6, "{name}: {}", at(x, y));
    }
    for (name, x, y) in [
        ("Azimir", 1_937.0, 1_126.0),
        ("Frostlands", 3_900.0, 700.0),
        ("Jah Keved", 3_200.0, 1_750.0),
        ("north Alethkar", 4_200.0, 1_900.0),
        ("Tu Bayla", 2_800.0, 1_600.0),
        ("south Herdaz", 3_900.0, 2_050.0),
        ("Shattered Plains", 4_500.0, 938.0),
    ] {
        assert!(at(x, y) < 0.05, "{name}: {}", at(x, y));
    }
}

#[test]
fn water_never_flows_uphill_before_or_after_packing() {
    let m = small_map();
    assert!(m.rivers.len() > 20);
    // Staircase corners in rasterised rivers used to leave a one-node "drawn" stub each: 236 of
    // 291 drawn stems on this map, against 14 of 58 once they are dropped.
    let drawn = m.rivers.iter().filter(|r| r.drawn);
    let stubs = drawn.clone().filter(|r| r.nodes.len() < 3).count();
    assert!(
        stubs * 2 < drawn.count(),
        "{stubs} one-node stubs on drawn rivers"
    );
    let packed = decode(&encode(m)).unwrap();
    for map in [m, &packed] {
        for r in &map.rivers {
            for n in r.nodes.windows(2) {
                let (up, down) = (map.z[n[0] as usize], map.z[n[1] as usize]);
                assert!(down.max(0.0) <= up, "{up} -> {down}");
            }
        }
    }
    let base = sampler(packed);
    for l in base.river_lines() {
        assert!(l.levels.windows(2).all(|w| w[1] <= w[0]));
        for (p, z) in l.points.iter().zip(&l.levels).filter(|(_, z)| **z > 5.0) {
            assert!(
                base.height(*p, 10.0) <= *z + 0.01,
                "river bed above its water at {p}"
            );
        }
    }
}

#[test]
fn packing_keeps_surfaces_rivers_and_heights() {
    let m = small_map();
    let bytes = encode(m);
    let d = decode(&bytes).unwrap();
    assert_eq!((d.grid, &d.surface), (m.grid, &m.surface));
    assert!(
        d.rivers
            .iter()
            .zip(&m.rivers)
            .all(|(a, b)| a.nodes == b.nodes && a.drawn == b.drawn)
    );
    for i in (0..m.z.len()).filter(|i| m.surface[*i] == Surface::Land) {
        assert!((d.z[i] - m.z[i]).abs() <= 0.51 * (1.0 + m.z[i] / 1_000.0) + 0.5);
    }
    for cut in [0, 3, 11, 40, bytes.len() / 2, bytes.len() - 1] {
        assert!(decode(&bytes[..cut]).is_err());
    }
}

#[test]
fn chasm_country_opens_at_the_warcamps() {
    let f = ChasmField::new(&controls().shattered);
    let camps = DVec2::new(4_362_240.0, 970_752.0);
    let east = |km: f64| f.inside(camps + DVec2::new(km * 1e3, 0.0));
    assert_eq!(east(-60.0), 0.0);
    assert!(east(0.0) < 0.35, "camps stand at the rim: {}", east(0.0));
    assert!(east(30.0) > 0.4, "{}", east(30.0));
    assert!(east(139.0) > 0.95);
    assert_eq!(east(360.0), 0.0);
}

#[test]
fn rivers_end_at_the_first_chasm() {
    let base = sampler(traced_map().clone());
    let lines = base.river_lines();
    let swallowed = lines.iter().filter(|l| l.swallowed).count();
    assert!(swallowed > 0, "no river reaches the Shattered Plains");
    for l in &lines {
        // Only the very end of a swallowed river may stand in a chasm.
        for w in l.points.windows(2) {
            for k in 0..20 {
                let p = w[0].lerp(w[1], k as f64 / 20.0);
                assert!(
                    base.chasms.inside(p) < 0.5,
                    "river deep in the plains at {p}"
                );
            }
        }
        if l.swallowed {
            let end = *l.points.last().unwrap();
            assert!(base.chasms.sample(end, 1.0).depth_m > 23.0, "ends at {end}");
            // The finished ground drops away there, and carries no water on the far side.
            let up = l.points[l.points.len() - 2];
            let on = (end - up).normalize();
            let level = *l.levels.last().unwrap();
            let past = base.sample(end + on * 12.0, 2.0);
            assert!(past.height < level - 15.0, "no drop at {end}: {past:?}");
            // Only the plunge pool, down on the floor.
            assert!(past.river_level.is_nan() || past.river_level < level - 15.0);
        }
    }
    // Along the way the water lies in its bed, whatever chasms pass by, and no chasm floor is wet.
    let mut checked = 0;
    for l in lines.iter().filter(|l| l.swallowed) {
        for w in l.points.windows(2) {
            for k in 0..200 {
                let t = k as f64 / 200.0;
                let side = (w[1] - w[0]).normalize().perp() * (k % 7 - 3) as f64 * 12.0;
                let s = base.sample(w[0].lerp(w[1], t) + side, 2.0);
                if s.river_m < s.river_width * 0.5 {
                    let hang = s.river_level - s.height;
                    assert!(hang < 10.0, "{hang} m of air under the water: {s:?}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 1_000);
}

#[test]
fn steep_rivers_drop_over_waterfalls() {
    let base = sampler(traced_map().clone());
    let falls = base.river_falls();
    assert!(falls.len() > 20, "{} falls", falls.len());
    for (i, f) in falls.iter().enumerate() {
        for g in &falls[..i] {
            let apart = f.pos.distance(g.pos);
            assert!(f.drop == 0.0 || g.drop == 0.0 || apart > 20_000.0);
        }
        let at = |m: f64| base.sample(f.pos + f.on * m, 2.0);
        let above = at(-0.6 * f.width as f64);
        // A chasm can be narrower than the river; its foot is the lowest ground close by.
        let below = if f.drop > 0.0 {
            at(25.0)
        } else {
            let foot = (1..12).map(|k| at(4.0 * k as f64));
            foot.min_by(|a, b| a.height.total_cmp(&b.height)).unwrap()
        };
        assert!((above.river_level - f.level).abs() < 6.0, "{f:?} {above:?}");
        let drop = if f.drop > 0.0 { f.drop } else { 24.0 };
        let fell = above.river_level - below.river_level;
        assert!(fell > 0.8 * drop, "falls {fell} m: {f:?}");
        assert!(below.height < below.river_level, "no pool: {below:?}");
        if f.drop > 0.0 {
            // Water keeps running downhill through the gorge.
            let mut last = below.river_level;
            for k in 1..30 {
                let s = at(25.0 + 10.0 * k as f64);
                if s.river_m < s.river_width * 0.5 {
                    assert!(s.river_level < last + 0.2, "rises at {k}: {f:?}");
                    last = s.river_level;
                }
            }
        }
    }
}

#[test]
fn coarse_chasms_average_the_fine_network() {
    let f = ChasmField::new(&controls().shattered);
    for c in [DVec2::new(4.42e6, 0.94e6), DVec2::new(4.50e6, 0.93e6)] {
        let mean = |cell: f32| {
            let n = 120;
            let p = |i: i32| DVec2::new((i % n) as f64, (i / n) as f64) * 211.3;
            (0..n * n)
                .map(|i| f.sample(c + p(i), cell).depth_m)
                .sum::<f32>()
                / (n * n) as f32
        };
        let fine = mean(4.0);
        for cell in [150.0, 600.0, 2_500.0, 10_000.0] {
            let r = mean(cell) / fine;
            assert!((0.8..1.25).contains(&r), "cell {cell}: {r} of {fine} m");
        }
    }
}

#[test]
fn storms_fade_west_and_steepen_east_faces() {
    let base = sampler(small_map().clone());
    let storm = |x: f64| base.sample(DVec2::new(x, 1.75e6), 100.0).storm;
    assert!(storm(4.6e6) > 0.5 && storm(4.6e6) > storm(3.2e6) && storm(3.2e6) > storm(1.1e6));
    assert!(storm(1.1e6) < 0.1);
    let (mut e, mut w) = ((0.0f32, 0), (0.0f32, 0));
    for i in 0..6_000 {
        let p = DVec2::new(4.35e6, 1.75e6)
            + DVec2::new((i % 80) as f64 * 1_931.0, (i / 80) as f64 * 2_377.0);
        let s = (base.height(p + DVec2::X * 100.0, 100.0)
            - base.height(p - DVec2::X * 100.0, 100.0))
            / 200.0;
        if s.abs() > 0.01 {
            let side = if s < 0.0 { &mut e } else { &mut w };
            *side = (side.0 + s.abs(), side.1 + 1);
        }
    }
    let ratio = (e.0 / e.1 as f32) / (w.0 / w.1 as f32);
    assert!(ratio > 1.1, "east/west slope ratio {ratio}");
}

/// Chasm cells of a square window sampled every `step` metres.
fn chasm_window(f: &ChasmField, at: DVec2, n: usize, step: f64) -> Vec<bool> {
    (0..n * n)
        .map(|i| {
            let p = at + DVec2::new((i % n) as f64, (i / n) as f64) * step;
            f.sample(p, step as f32).depth_m > 22.0
        })
        .collect()
}

/// Sizes of the connected groups of `want` cells that do not touch the window edge.
fn enclosed(m: &[bool], n: usize, want: bool) -> Vec<usize> {
    let mut seen = vec![false; m.len()];
    let mut out = Vec::new();
    for s in 0..m.len() {
        if seen[s] || m[s] != want {
            continue;
        }
        let (mut stack, mut size, mut edge) = (vec![s], 0, false);
        seen[s] = true;
        while let Some(i) = stack.pop() {
            size += 1;
            let (x, y) = (i % n, i / n);
            edge |= x == 0 || y == 0 || x == n - 1 || y == n - 1;
            for (ox, oy) in [(0, 1), (2, 1), (1, 0), (1, 2)] {
                let (x, y) = ((x + ox).wrapping_sub(1), (y + oy).wrapping_sub(1));
                if x < n && y < n && !seen[y * n + x] && m[y * n + x] == want {
                    seen[y * n + x] = true;
                    stack.push(y * n + x);
                }
            }
        }
        if !edge {
            out.push(size);
        }
    }
    out
}

#[test]
fn chasms_do_not_jump_when_the_nearest_plateau_changes() {
    // Bisectors used to continue past their junctions here, then vanish
    // mid-wall. A one-centimetre traverse could cross a 122 m step.
    let f = ChasmField::new(&controls().shattered);
    for (x, y) in [
        (4_371_851.213, 969_092.139),
        (4_389_339.774, 956_407.141),
        (4_500_696.687, 937_870.601),
        (4_440_160.290, 900_928.368),
        (4_555_587.184, 985_000.000),
        (4_627_569.672, 892_407.671),
    ] {
        let p = DVec2::new(x, y);
        for dir in [DVec2::X, DVec2::Y] {
            for scale in [0.5, 4.0, 64.0, 256.0, 1_024.0] {
                let left = f.sample(p - dir * 0.005, scale);
                let right = f.sample(p + dir * 0.005, scale);
                assert!(
                    (left.depth_m - right.depth_m).abs() < 1.0,
                    "at {p} with footprint {scale}, {left:?} to {right:?}"
                );
            }
        }
    }
}

#[test]
fn chasms_join_up_and_enclose_plateaus() {
    let f = ChasmField::new(&controls().shattered);
    for (x, y) in [(4.390e6, 0.957e6), (4.500e6, 0.935e6), (4.440e6, 0.900e6)] {
        let (n, step) = (600, 10.0);
        let m = chasm_window(&f, DVec2::new(x, y), n, step);
        let carved = m.iter().filter(|v| **v).count();
        let stray: usize = enclosed(&m, n, true).iter().sum();
        assert!(
            stray * 50 < carved,
            "{stray} of {carved} chasm cells are cut off at {x}"
        );
        // Plateaus of at least 200 m across, wholly inside the window.
        let plateaus = enclosed(&m, n, false).iter().filter(|s| **s > 400).count();
        assert!(plateaus >= 6, "{plateaus} plateaus at {x}");
    }
}

#[test]
fn leaned_ridges_never_fold() {
    for i in 0..40_000i64 {
        let p = DVec2::new(i as f64 * 0.37, i as f64 * 0.113);
        let step = amplify::leaned_ridge(7, p + DVec2::X * 1e-3) - amplify::leaned_ridge(7, p);
        assert!(step.abs() < 0.02, "jump of {step} at {p}");
    }
}
