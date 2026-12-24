//! Where land ends and water begins, and how high the land is: the one place that turns the packed
//! base terrain into ground for geology, the world pack, ocean cover and LOD 0.
//!
//! Coast, lakes and sea floor are part of the base terrain; nothing else decides what is water.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use crate::streams::{Stretch, stretches};
use glam::DVec2;
use rayon::prelude::*;
use roshar_lore::terrain::ShatteredPlainsControl;
use roshar_pack::WorldPack;

use crate::base_terrain::{BaseSample, Grid, Surface, TerrainBase, decode};
use crate::beyond::{self, Site};
use crate::city::City;
use crate::cover::Climate;
use crate::geology::MacroSample;
use crate::habitation::RoadIndex;
use crate::noise::{hash2, splitmix64, u64_to_f32};

/// Reference scale for ground levels that several samples must agree on.
const LEVEL_CELL_M: f32 = 40.0;

/// The volcanic range: hot rock lies close enough to the surface for craters with warm pools
/// within `VOLCANIC_REACH_M` of this line. A fact of geology, so it is stated here and not read
/// from the biome map, which only describes what grows on top.
const VOLCANIC_AXIS: [DVec2; 3] = [
    DVec2::new(3_568_000.0, 1_867_000.0),
    DVec2::new(3_524_000.0, 1_600_000.0),
    DVec2::new(3_479_000.0, 1_392_000.0),
];
const VOLCANIC_REACH_M: f64 = 48_000.0;
/// At most one crater per cell of this size, well inside it, and in half of the cells none.
const CALDERA_CELL_M: f64 = 27_000.0;
const CALDERA_MIN_HEIGHT_M: f32 = 1_300.0;

/// A volcanic crater holding a warm pool.
#[derive(Clone, Copy, Debug)]
pub struct Caldera {
    pub center: DVec2,
    /// From the centre to the crest of the rim.
    pub radius_m: f32,
    /// Height of the rim over the pool.
    pub rim_m: f32,
    pub pool_m: f32,
    pub seed: u64,
}

impl Caldera {
    /// Small craters have no shore wide enough for houses, and the highest are too bleak.
    pub fn has_village(&self) -> bool {
        self.radius_m >= 230.0 && self.pool_m < 3_000.0
    }

    /// Beyond this the ground is untouched.
    pub fn reach_m(&self) -> f32 {
        self.radius_m * 1.65
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LandSample {
    pub terrain: BaseSample,
    /// Distance to the nearest sea or lake shore, positive on land.
    pub shore_m: f32,
    /// What lies beyond that shore.
    pub water: Surface,
}

pub struct Land {
    base: Option<TerrainBase>,
    /// Kind of the water nearest to every node.
    water: Vec<Surface>,
    /// By cell of the `CALDERA_CELL_M` lattice.
    calderas: HashMap<(i64, i64), Caldera>,
    pub(crate) roads: RoadIndex,
    pub(crate) climate: Climate,
    pub(crate) cities: Vec<City>,
    pub(crate) camps: Vec<City>,
    beyond: OnceLock<Vec<Site>>,
    streams: OnceLock<Vec<Stretch>>,
}

/// The land of `world`, decoded from its pack on first use. Panics on a corrupt pack; call
/// `prepare_world` at load to get an error instead.
pub fn land(world: &WorldPack) -> &Land {
    world
        .derived
        .get_or_init(|| Land::new(world).expect("valid base terrain in the world pack"))
}

impl Land {
    /// `0..1`: how far a city has evened out the ground here for its streets.
    pub(crate) fn paved(&self, xy: DVec2) -> f32 {
        let paved = self.cities.iter().map(|c| c.paved(xy));
        paved.fold(0.0, f32::max)
    }

    pub fn new(world: &WorldPack) -> Result<Self, String> {
        let t = &world.terrain;
        if t.base.is_empty() {
            return Ok(Self {
                base: None,
                water: Vec::new(),
                calderas: HashMap::new(),
                roads: RoadIndex::new(world),
                climate: Climate::new(world),
                cities: world.cities.iter().map(City::new).collect(),
                camps: world.warcamps.iter().map(City::camp).collect(),
                beyond: OnceLock::new(),
                streams: OnceLock::new(),
            });
        }
        let shattered = ShatteredPlainsControl {
            center: t.shattered_center,
            radius_km: t.shattered_radius_km,
            elevation_m: t.shattered_elevation_m,
            relief_m: t.shattered_relief_m,
        };
        let base = TerrainBase::new(decode(&t.base)?, t.plains.clone(), &shattered);
        let mut land = Self {
            water: nearest_water(&base.map.grid, &base.map.surface),
            base: Some(base),
            calderas: HashMap::new(),
            roads: RoadIndex::new(world),
            climate: Climate::new(world),
            cities: world.cities.iter().map(City::new).collect(),
            camps: world.warcamps.iter().map(City::camp).collect(),
            beyond: OnceLock::new(),
            streams: OnceLock::new(),
        };
        land.calderas = land.find_calderas(world.seed);
        Ok(land)
    }

    /// What stands in Shadesmar only. Made when somebody first goes there.
    pub(crate) fn beyond(&self, world: &WorldPack) -> &[Site] {
        self.beyond.get_or_init(|| beyond::sites(world))
    }

    /// All pieces of all rivers.
    pub(crate) fn streams(&self) -> &[Stretch] {
        self.streams
            .get_or_init(|| self.base.as_ref().map(stretches).unwrap_or_default())
    }

    pub fn base(&self) -> Option<&TerrainBase> {
        self.base.as_ref()
    }

    /// The only crater that can reach `p`.
    pub fn caldera(&self, p: DVec2) -> Option<&Caldera> {
        // The index contains only cells along the volcanic range. Expand the
        // bounding box by a full cell to keep the edge cells of find_calderas.
        let pad = VOLCANIC_REACH_M + CALDERA_CELL_M;
        let [lo, hi] =
            [DVec2::min, DVec2::max].map(|f| VOLCANIC_AXIS.into_iter().reduce(f).unwrap());
        if p.cmplt(lo - pad).any() || p.cmpgt(hi + pad).any() {
            return None;
        }
        let c = (p / CALDERA_CELL_M).floor();
        self.calderas.get(&(c.x as i64, c.y as i64))
    }

    /// Every crater, in a fixed order.
    pub fn calderas(&self) -> Vec<Caldera> {
        let mut all: Vec<_> = self.calderas.iter().collect();
        all.sort_by_key(|(cell, _)| **cell);
        all.into_iter().map(|(_, c)| *c).collect()
    }

    /// Craters that reach into the box from `min` to `max`.
    pub fn calderas_in(&self, min: DVec2, max: DVec2) -> Vec<Caldera> {
        let (a, b) = (
            (min / CALDERA_CELL_M).floor(),
            (max / CALDERA_CELL_M).floor(),
        );
        let cells =
            (a.y as i64..=b.y as i64).flat_map(|y| (a.x as i64..=b.x as i64).map(move |x| (x, y)));
        cells
            .filter_map(|cell| self.calderas.get(&cell).copied())
            .filter(|c| {
                let r = c.reach_m() as f64;
                (c.center + r).cmpge(min).all() && (c.center - r).cmple(max).all()
            })
            .collect()
    }

    /// Ground at `p` for vertex spacing `cell`, or `None` in a pack without base terrain.
    pub fn sample(&self, p: DVec2, cell: f32) -> Option<LandSample> {
        let base = self.base.as_ref()?;
        let mut terrain = base.sample(p, cell);
        if terrain.shore_m <= 0.0 {
            terrain.height = terrain.water - shown_depth(terrain.water - terrain.height);
        }
        Some(LandSample {
            shore_m: terrain.shore_m,
            terrain,
            water: self.water[base.map.grid.node(p)],
        })
    }

    /// Mean land height within a square of side `size` around `p`, water counting as zero.
    pub fn mean_height(&self, p: DVec2, size: f64) -> f32 {
        let Some(map) = self.base.as_ref().map(|b| &b.map) else {
            return 0.0;
        };
        let (x, y) = node_box(&map.grid, p - size * 0.5, size);
        let n = (x.len() * y.len()) as f32;
        let rows = y.map(|j| {
            x.clone()
                .map(|i| map.z[j * map.grid.w + i].max(0.0))
                .sum::<f32>()
        });
        (rows.sum::<f32>() / n).max(1.0)
    }

    /// Ground, lake surface or sea floor averaged over about `size` metres.
    pub fn overview_height(&self, p: DVec2, size: f64) -> Option<f32> {
        let s = self.sample(p, size as f32)?;
        let lake = s.terrain.water > 0.0;
        Some(if lake {
            s.terrain.water
        } else {
            s.terrain.height
        })
    }

    /// Lowest and highest node in the square of side `size` at `origin`, with room for detail.
    pub fn height_range(&self, origin: DVec2, size: f64) -> (f32, f32) {
        let Some(map) = self.base.as_ref().map(|b| &b.map) else {
            return (0.0, 0.0);
        };
        let (x, y) = node_box(&map.grid, origin, size);
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for j in y {
            for z in &map.z[j * map.grid.w..][x.clone()] {
                (lo, hi) = (lo.min(*z), hi.max(*z));
            }
        }
        (lo.min(0.0), hi.max(0.0) * 1.08 + 40.0)
    }

    /// Natural ground level at an authored place, the same at every LOD.
    pub fn level(&self, world: &WorldPack, p: DVec2) -> f32 {
        match &self.base {
            Some(b) => b.height(p, LEVEL_CELL_M),
            None => world.sample_macro_height(p),
        }
    }

    /// The ground without the chasms carved into it, given the carved `height`.
    pub fn fill_chasms(&self, p: DVec2, cell: f32, height: f32) -> f32 {
        height
            + self
                .base
                .as_ref()
                .map_or(0.0, |b| b.chasms.sample(p, cell).depth_m)
    }

    fn find_calderas(&self, seed: u64) -> HashMap<(i64, i64), Caldera> {
        let Some(base) = &self.base else {
            return HashMap::new();
        };
        let [lo, hi] =
            [DVec2::min, DVec2::max].map(|f| VOLCANIC_AXIS.into_iter().reduce(f).unwrap());
        let lo = ((lo - VOLCANIC_REACH_M) / CALDERA_CELL_M).floor();
        let n = ((hi + VOLCANIC_REACH_M) / CALDERA_CELL_M).ceil() - lo;
        (0..(n.x * n.y) as i64)
            .into_par_iter()
            .filter_map(|k| {
                let cell = (lo.x as i64 + k % n.x as i64, lo.y as i64 + k / n.x as i64);
                Some((cell, find_caldera(base, seed, cell)?))
            })
            .collect()
    }
}

/// The best place for a crater among a few dozen in `cell`: a shoulder or bench high in the
/// volcanic range, clear of rivers.
fn find_caldera(base: &TerrainBase, seed: u64, cell: (i64, i64)) -> Option<Caldera> {
    let mut h = hash2(seed ^ 0x404E_CA1D, cell.0, cell.1);
    let mut next = || {
        h = splitmix64(h);
        h
    };
    let corner = DVec2::new(cell.0 as f64, cell.1 as f64) * CALDERA_CELL_M;
    if u64_to_f32(next()) > 0.5 {
        return None;
    }
    // Many small craters, few large ones.
    let radius_m = 170.0 + 330.0 * u64_to_f32(next()).powi(2);
    let mut best: Option<(f32, Caldera)> = None;
    for _ in 0..64 {
        let at = DVec2::new(u64_to_f32(next()) as f64, u64_to_f32(next()) as f64) * 0.9 + 0.05;
        let center = corner + at * CALDERA_CELL_M;
        let rim_m = radius_m * (0.26 + 0.18 * u64_to_f32(next()));
        let axis = VOLCANIC_AXIS
            .windows(2)
            .map(|w| {
                let d = w[1] - w[0];
                let t = ((center - w[0]).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                center.distance(w[0] + d * t)
            })
            .fold(f64::INFINITY, f64::min);
        let s = base.sample(center, radius_m);
        if axis > VOLCANIC_REACH_M || s.height < CALDERA_MIN_HEIGHT_M || s.river_m < f32::INFINITY {
            continue;
        }
        // A crater needs a shoulder or a bench, not a mountainside.
        let (mut a, mut b) = (s.height, s.height);
        let mut dry = true;
        for q in 0..8 {
            let d = DVec2::from_angle(q as f64 * std::f64::consts::TAU / 8.0);
            let s = base.sample(center + d * radius_m as f64 * 1.3, radius_m);
            dry &= s.river_m == f32::INFINITY;
            (a, b) = (a.min(s.height), b.max(s.height));
        }
        let tilt = (b - a) / radius_m;
        if !dry || tilt > 0.62 {
            continue;
        }
        let score = tilt - (s.height - CALDERA_MIN_HEIGHT_M) / 3_000.0;
        if best.is_none_or(|(k, _)| score < k) {
            let pool_m = (a + b) * 0.5 - 14.0;
            let seed = next();
            best = Some((
                score,
                Caldera {
                    center,
                    radius_m,
                    rim_m,
                    pool_m,
                    seed,
                },
            ));
        }
    }
    best.map(|(_, c)| c)
}

/// The sea floor drops kilometres, but nothing shows it below the first few hundred metres, while
/// culling measures distance and relief by it.
fn shown_depth(d: f32) -> f32 {
    900.0 * (1.0 - (-d / 900.0).exp())
}

/// Nodes in the square of side `size` at `origin`, at least one along each axis.
fn node_box(g: &Grid, origin: DVec2, size: f64) -> (Range<usize>, Range<usize>) {
    let span = |o: f64, n: usize| {
        let a = ((o / g.dx).round().max(0.0) as usize).min(n - 1);
        let b = (((o + size) / g.dx).round().max(0.0) as usize).min(n - 1);
        a..b + 1
    };
    (span(origin.x, g.w), span(origin.y, g.h))
}

fn no_river(height: f32) -> BaseSample {
    BaseSample {
        height,
        water: f32::NAN,
        river_level: f32::NAN,
        river_m: f32::INFINITY,
        ..BaseSample::default()
    }
}

/// Coast and ground from the macro grids, before a base terrain has been solved.
pub fn prior(m: &MacroSample) -> LandSample {
    let lake = m.purelake_w > 0.5;
    let shore_m = if lake {
        (0.5 - m.purelake_w) * 8_000.0
    } else {
        m.macro_h * 60.0
    };
    LandSample {
        terrain: BaseSample {
            storm: m.storm,
            ..no_river(m.macro_h)
        },
        shore_m,
        water: if m.purelake_w > 0.15 {
            Surface::Purelake
        } else {
            Surface::Sea
        },
    }
}

fn nearest_water(g: &Grid, surface: &[Surface]) -> Vec<Surface> {
    let mut kind = surface.to_vec();
    let mut front: Vec<usize> = (0..g.len()).filter(|&i| kind[i] != Surface::Land).collect();
    while !front.is_empty() {
        let mut next = Vec::new();
        for i in front {
            let (x, y) = (i % g.w, i / g.w);
            for (ok, j) in [
                (x > 0, i.wrapping_sub(1)),
                (x + 1 < g.w, i + 1),
                (y > 0, i.wrapping_sub(g.w)),
                (y + 1 < g.h, i + g.w),
            ] {
                if ok && kind[j] == Surface::Land {
                    kind[j] = kind[i];
                    next.push(j);
                }
            }
        }
        front = next;
    }
    kind
}
