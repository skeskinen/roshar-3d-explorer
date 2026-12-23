//! What covers the ground. Terrain and climate decide: height, slope, shelter, storms, water nearby.
//!
//! The biome maps enter only as `Climate`, a set of weights blurred over tens of kilometres, so
//! neighbouring regions run into each other as mixed patches instead of meeting at a line. Nothing
//! here feeds back into the shape of the ground.

use glam::{DVec2, Vec3};
use rayon::prelude::*;
use roshar_pack::{
    Biome, Ground, LOD0_COVER_SIDE, REGION_COLS, REGION_ROWS, REGION_SIZE_M, WorldPack,
};

use crate::noise::smoothstep;

/// One weight per biome, with the two water slots reused for coasts that differ from the rest.
pub const CLASSES: usize = Biome::COUNT;
const HERDAZ: usize = Biome::Ocean as usize;
const IRI: usize = Biome::Purelake as usize;
const HERDAZ_NATION: u16 = 13;
const IRI_NATION: u16 = 19;

const W: usize = (REGION_COLS * LOD0_COVER_SIDE) as usize;
const H: usize = (REGION_ROWS * LOD0_COVER_SIDE) as usize;
const CELL_M: f64 = REGION_SIZE_M / LOD0_COVER_SIDE as f64;
/// Class weights, storm exposure and population.
const SLOTS: usize = CLASSES + 2;
const PEOPLE: usize = CLASSES + 1;
/// Passes of a 3 x 3 box blur: a Gaussian of about 25 km, and of 13 km for the small Valley.
const BLUR_PASSES: usize = 14;
const VALLEY_BLUR_PASSES: usize = 4;

/// Regional climate on the 8 km grid. Empty for a world without regions.
#[derive(Default)]
pub struct Climate {
    cells: Vec<[u8; SLOTS]>,
}

/// Climate at one place.
#[derive(Clone, Copy, Debug, Default)]
pub struct Zone {
    /// Weights of the classes, sum 1.
    pub weight: [f32; CLASSES],
    pub storm: f32,
    /// How settled the wider country is.
    pub people: f32,
}

/// The biome of a place by name.
pub struct Label {
    pub biome: Biome,
    pub nation: Option<u16>,
}

impl Climate {
    pub fn new(world: &WorldPack) -> Self {
        if world.regions.len() != (REGION_COLS * REGION_ROWS) as usize {
            return Self::default();
        }
        let side = LOD0_COVER_SIDE as usize;
        let mut class = vec![u8::MAX; W * H];
        let mut storm = vec![0.0f32; W * H];
        let mut people = vec![0.0f32; W * H];
        for (i, class) in class.iter_mut().enumerate() {
            let (x, y) = (i % W, i / W);
            let r = world.region((x / side) as u32, (y / side) as u32);
            let k = y % side * side + x % side;
            storm[i] = r.storm_exposure[k] as f32;
            people[i] = r.population[k] as f32;
            *class = match (r.biomes[k], r.nation_id) {
                (Biome::Ocean | Biome::Purelake, _) => continue,
                (Biome::StormCoast, HERDAZ_NATION) => HERDAZ as u8,
                (Biome::StormCoast, IRI_NATION) => IRI as u8,
                (b, _) => b as u8,
            };
        }
        // Water takes the climate of the nearest land.
        let mut front: Vec<usize> = (0..W * H).filter(|&i| class[i] != u8::MAX).collect();
        // A water-only pack has no land from which to extend the climate.
        if front.is_empty() {
            return Self::default();
        }
        while !front.is_empty() {
            let mut next = Vec::new();
            for i in front {
                let (x, y) = (i % W, i / W);
                for (ok, j) in [
                    (x > 0, i.wrapping_sub(1)),
                    (x + 1 < W, i + 1),
                    (y > 0, i.wrapping_sub(W)),
                    (y + 1 < H, i + W),
                ] {
                    if ok && class[j] == u8::MAX {
                        class[j] = class[i];
                        storm[j] = storm[i];
                        people[j] = people[i];
                        next.push(j);
                    }
                }
            }
            front = next;
        }
        let planes: Vec<Vec<f32>> = (0..SLOTS)
            .into_par_iter()
            .map(|s| {
                let mut p = match s {
                    CLASSES => storm.clone(),
                    PEOPLE => people.clone(),
                    _ => class
                        .iter()
                        .map(|&c| (c as usize == s) as u8 as f32 * 255.0)
                        .collect(),
                };
                let valley = s == Biome::NightwatcherValley as usize;
                let mut row = vec![0.0; p.len()];
                for _ in 0..if valley {
                    VALLEY_BLUR_PASSES
                } else {
                    BLUR_PASSES
                } {
                    box_blur(&mut p, &mut row);
                }
                p
            })
            .collect();
        let cells = (0..W * H)
            .map(|i| std::array::from_fn(|s| planes[s][i].round() as u8))
            .collect();
        Self { cells }
    }

    pub fn at(&self, p: DVec2) -> Zone {
        let mut out = Zone::default();
        if self.cells.is_empty() {
            out.weight[Biome::AlethiHeartland as usize] = 1.0;
            out.storm = 0.5;
            return out;
        }
        let g =
            (p / CELL_M - 0.5).clamp(DVec2::ZERO, DVec2::new(W as f64 - 1.001, H as f64 - 1.001));
        let (x, y) = (g.x as usize, g.y as usize);
        let (fx, fy) = ((g.x - x as f64) as f32, (g.y - y as f64) as f32);
        let i = y * W + x;
        let mut v = [0.0f32; SLOTS];
        for (c, k) in [
            (i, (1.0 - fx) * (1.0 - fy)),
            (i + 1, fx * (1.0 - fy)),
            (i + W, (1.0 - fx) * fy),
            (i + W + 1, fx * fy),
        ] {
            for (v, c) in v.iter_mut().zip(&self.cells[c]) {
                *v += *c as f32 * k;
            }
        }
        out.storm = v[CLASSES] / 255.0;
        out.people = v[PEOPLE] / 255.0;
        let sum: f32 = v[..CLASSES].iter().sum::<f32>().max(1.0);
        for (o, v) in out.weight.iter_mut().zip(&v) {
            *o = v / sum;
        }
        out
    }
}

fn box_blur(p: &mut [f32], rows: &mut [f32]) {
    for (s, row) in p.chunks_exact(W).zip(rows.chunks_exact_mut(W)) {
        row[0] = (s[0] + s[0] + s[1]) / 3.0;
        for x in 1..W - 1 {
            row[x] = (s[x - 1] + s[x] + s[x + 1]) / 3.0;
        }
        row[W - 1] = (s[W - 2] + s[W - 1] + s[W - 1]) / 3.0;
    }
    for (y, dst) in p.chunks_exact_mut(W).enumerate() {
        let a = &rows[y.saturating_sub(1) * W..][..W];
        let b = &rows[y * W..][..W];
        let c = &rows[(y + 1).min(H - 1) * W..][..W];
        for x in 0..W {
            dst[x] = (a[x] + b[x] + c[x]) / 3.0;
        }
    }
}

/// `e^x`, near enough for weights.
#[inline]
fn exp(x: f32) -> f32 {
    // (1 + x/32)^32, positive over the whole noise range.
    let y = 1.0 + x.clamp(-7.0, 7.0) * (1.0 / 32.0);
    let y = y * y;
    let y = y * y;
    let y = y * y;
    let y = y * y;
    y * y
}

/// Unit vectors that give every class or ground its own mixture of two noise fields.
const fn spread<const N: usize>() -> [[f32; 2]; N] {
    // Rotation by the golden angle.
    let (c, s) = (-0.737_368_9_f32, 0.675_490_3_f32);
    let mut out = [[1.0, 0.0]; N];
    let mut i = 1;
    while i < N {
        let [x, y] = out[i - 1];
        out[i] = [x * c - y * s, x * s + y * c];
        i += 1;
    }
    out
}
const CLASS_DIR: [[f32; 2]; CLASSES] = spread();
const GROUND_DIR: [[f32; 2]; 8] = spread();

impl Zone {
    /// Break the smooth weights into patches with two noise fields, and name the winner. Colours
    /// follow the returned weights; plants and names change over in sharper patches.
    pub fn patchy(&self, noise: [f32; 2]) -> (Zone, Label) {
        let mut out = *self;
        let mut sum = 0.0;
        let mut winner = Biome::AlethiHeartland as usize;
        let mut best = 0.0;
        for (i, w) in out.weight.iter_mut().enumerate() {
            if *w == 0.0 {
                continue;
            }
            let e = exp(1.7 * (noise[0] * CLASS_DIR[i][0] + noise[1] * CLASS_DIR[i][1]));
            *w *= e;
            sum += *w;
            let score = *w * e;
            if score > best {
                best = score;
                winner = i;
            }
        }
        if sum > 0.0 {
            out.weight.iter_mut().for_each(|w| *w /= sum);
        } else {
            out.weight[winner] = 1.0;
        }
        let biome = match winner {
            HERDAZ | IRI => Biome::StormCoast,
            i => Biome::ALL[i],
        };
        let nation = match winner {
            HERDAZ => Some(HERDAZ_NATION),
            IRI => Some(IRI_NATION),
            _ => None,
        };
        (out, Label { biome, nation })
    }

    /// The two coastal variants have distinct tints but the same vegetation.
    pub fn vegetation(self) -> [f32; CLASSES] {
        let mut mix = self.weight;
        mix[Biome::StormCoast as usize] += mix[HERDAZ] + mix[IRI];
        mix[HERDAZ] = 0.0;
        mix[IRI] = 0.0;
        mix
    }

    pub fn of(&self, b: Biome) -> f32 {
        match b {
            Biome::Ocean | Biome::Purelake => 0.0,
            Biome::StormCoast => self.weight[b as usize] + self.weight[HERDAZ] + self.weight[IRI],
            _ => self.weight[b as usize],
        }
    }

    /// Share of country where people farm.
    pub fn arable(&self) -> f32 {
        const ARABLE: [f32; CLASSES] = [
            1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0,
        ];
        self.mean(&ARABLE)
    }

    /// Look of a place covered with `ground` alone.
    pub fn tone(&self, ground: Ground) -> Tone {
        self.regional_tone().with_ground(ground, self.tint())
    }

    fn regional_tone(&self) -> Tone {
        let w = |b: Biome| self.weight[b as usize];
        Tone {
            horneater: w(Biome::HorneaterPeaks),
            shattered: w(Biome::ShatteredPlains),
            aimia: w(Biome::AimianRuins),
            nightwatcher: w(Biome::NightwatcherValley),
            iri: self.weight[IRI],
            shin: w(Biome::Shinovar),
            reshi: w(Biome::ReshiArchipelago),
            ..Tone::default()
        }
    }

    fn tint(&self) -> Vec3 {
        self.weight
            .iter()
            .zip(&TINT)
            .map(|(k, t)| Vec3::from(*t) * *k)
            .sum()
    }

    fn mean(&self, table: &[f32; CLASSES]) -> f32 {
        self.weight.iter().zip(table).map(|(w, t)| w * t).sum()
    }
}

/// Colour and character of a patch of ground, averaged over whatever it is a mixture of.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tone {
    pub rgb: Vec3,
    pub rough: f32,
    /// Shares of snow, basalt, sand, chasm stone, and pale stone (cremstone and highland rock).
    pub snow: f32,
    pub basalt: f32,
    pub sand: f32,
    pub chasm: f32,
    pub pale: f32,
    /// Regional weights.
    pub horneater: f32,
    pub shattered: f32,
    pub aimia: f32,
    pub nightwatcher: f32,
    pub iri: f32,
    pub shin: f32,
    pub reshi: f32,
}

impl Tone {
    pub const LEN: usize = 16;

    pub fn to_array(self) -> [f32; Self::LEN] {
        let c = self.rgb;
        [
            c.x,
            c.y,
            c.z,
            self.rough,
            self.snow,
            self.basalt,
            self.sand,
            self.chasm,
            self.pale,
            self.horneater,
            self.shattered,
            self.aimia,
            self.nightwatcher,
            self.iri,
            self.shin,
            self.reshi,
        ]
    }

    pub fn from_array(a: [f32; Self::LEN]) -> Self {
        let [
            r,
            g,
            b,
            rough,
            snow,
            basalt,
            sand,
            chasm,
            pale,
            horneater,
            shattered,
            aimia,
            nightwatcher,
            iri,
            shin,
            reshi,
        ] = a;
        Self {
            rgb: Vec3::new(r, g, b),
            rough,
            snow,
            basalt,
            sand,
            chasm,
            pale,
            horneater,
            shattered,
            aimia,
            nightwatcher,
            iri,
            shin,
            reshi,
        }
    }

    /// The same place once people or water changed its ground.
    pub fn covered(self, ground: Ground) -> Self {
        self.with_ground(ground, Vec3::new(1.0, 0.98, 0.95))
    }

    fn with_ground(self, ground: Ground, tint: Vec3) -> Self {
        Self {
            rgb: ground_rgb(ground) * tint,
            rough: ground_roughness(ground),
            snow: (ground == Ground::Snow) as u8 as f32,
            basalt: (ground == Ground::VolcanicRock) as u8 as f32,
            sand: (ground == Ground::Sand) as u8 as f32,
            chasm: (ground == Ground::ChasmRock) as u8 as f32,
            pale: matches!(ground, Ground::Cremstone | Ground::HighlandRock) as u8 as f32,
            ..self
        }
    }
}

/// Mean linear colour of each ground texture (kept in step with the renderer's `textures/ground.rs`).
const GROUND_RGB: [[f32; 3]; 16] = [
    [0.018, 0.076, 0.164],
    [0.068, 0.329, 0.410],
    [0.217, 0.195, 0.158],
    [0.154, 0.142, 0.122],
    [0.124, 0.123, 0.113],
    [0.187, 0.178, 0.150],
    [0.266, 0.193, 0.118],
    [0.075, 0.131, 0.033],
    [0.161, 0.194, 0.066],
    [0.400, 0.455, 0.540],
    [0.114, 0.105, 0.114],
    [0.347, 0.291, 0.194],
    [0.174, 0.165, 0.157],
    [0.246, 0.212, 0.160],
    [0.204, 0.145, 0.089],
    [0.210, 0.199, 0.179],
];

pub fn ground_rgb(g: Ground) -> Vec3 {
    Vec3::from(GROUND_RGB[g as usize])
}

/// Ground that nature blends without borders.
pub fn is_blended(g: Ground) -> bool {
    NATURAL.contains(&g)
}

pub fn ground_roughness(g: Ground) -> f32 {
    match g {
        Ground::Ocean | Ground::PurelakeWater => 0.15,
        Ground::ChasmRock => 0.36,
        Ground::Snow => 0.44,
        Ground::Sand => 0.58,
        Ground::Cobble => 0.46,
        Ground::Foundation => 0.62,
        Ground::Cremstone | Ground::Shale | Ground::HighlandRock | Ground::VolcanicRock => 0.80,
        _ => 0.88,
    }
}

/// Faint cast of each class: herdazian and other coasts, then the biomes in order.
const TINT: [[f32; 3]; CLASSES] = [
    [0.99, 0.98, 0.95],
    [1.02, 0.98, 0.92],
    [1.05, 0.94, 0.83],
    [0.96, 0.95, 0.93],
    [0.92, 0.95, 1.01],
    [1.00, 0.93, 0.90],
    [0.93, 0.90, 0.92],
    [0.94, 0.96, 1.01],
    [1.12, 1.02, 0.84],
    [1.06, 0.97, 0.84],
    [0.97, 1.02, 0.95],
    [0.93, 0.95, 1.00],
    [1.00, 0.98, 0.95],
    [1.02, 1.01, 0.93],
    [0.88, 0.89, 0.90],
    [0.75, 0.96, 0.78],
];

/// How readily moss, vines and rockbud colour damp sheltered ground.
const FERTILE: [f32; CLASSES] = [
    0.55, 0.60, 0.22, 0.20, 0.22, 0.75, 0.60, 0.35, 0.35, 0.42, 0.55, 0.45, 0.65, 0.95, 0.10, 0.70,
];

/// Height above which snow lies in an ordinary year.
const SNOW_LINE: [f32; CLASSES] = [
    2350.0, 2250.0, 2250.0, 2250.0, 700.0, 2250.0, 2350.0, 1950.0, 2350.0, 2450.0, 2250.0, 2050.0,
    2250.0, 2350.0, 2250.0, 2250.0,
];

/// Grounds that nature mixes, in the order of the tables below.
const NATURAL: [Ground; 8] = [
    Ground::Cremstone,
    Ground::Shale,
    Ground::HighlandRock,
    Ground::SteppeSoil,
    Ground::ShinGrass,
    Ground::Sand,
    Ground::VolcanicRock,
    Ground::Snow,
];
const CREM: usize = 0;
const SHALE: usize = 1;
const ROCK: usize = 2;
const GRASS: usize = 4;
const SAND: usize = 5;
const BASALT: usize = 6;
const SNOW: usize = 7;

/// Shares on gentle low ground.
const LOW: [[f32; 8]; CLASSES] = [
    [0.50, 0.18, 0.32, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.76, 0.18, 0.06, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.94, 0.06, 0.00, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.58, 0.28, 0.14, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.12, 0.34, 0.54, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.52, 0.40, 0.08, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.42, 0.34, 0.14, 0.00, 0.00, 0.00, 0.10, 0.00],
    [0.62, 0.28, 0.10, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.28, 0.00, 0.00, 0.72, 0.00, 0.00, 0.00, 0.00],
    [0.16, 0.04, 0.00, 0.80, 0.00, 0.00, 0.00, 0.00],
    [0.00, 0.00, 0.00, 0.04, 0.96, 0.00, 0.00, 0.00],
    [0.62, 0.30, 0.08, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.74, 0.20, 0.06, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.78, 0.12, 0.10, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.72, 0.18, 0.10, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.00, 0.02, 0.00, 0.00, 0.98, 0.00, 0.00, 0.00],
];

/// Shares on gentle high ground.
const HIGH: [[f32; 8]; CLASSES] = [
    [0.15, 0.40, 0.45, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.14, 0.52, 0.34, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.70, 0.24, 0.06, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.14, 0.48, 0.38, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.00, 0.26, 0.74, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.14, 0.52, 0.34, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.04, 0.20, 0.36, 0.00, 0.00, 0.00, 0.40, 0.00],
    [0.10, 0.22, 0.68, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.60, 0.15, 0.25, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.50, 0.15, 0.20, 0.15, 0.00, 0.00, 0.00, 0.00],
    [0.04, 0.12, 0.44, 0.00, 0.40, 0.00, 0.00, 0.00],
    [0.10, 0.26, 0.64, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.16, 0.46, 0.38, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.30, 0.30, 0.40, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.30, 0.40, 0.30, 0.00, 0.00, 0.00, 0.00, 0.00],
    [0.00, 0.10, 0.30, 0.00, 0.60, 0.00, 0.00, 0.00],
];

/// The ground at one place, as far as cover cares.
pub struct Site {
    pub height: f32,
    /// Slope relative to the point where soil and crem stop holding.
    pub steep: f32,
    pub slope: f32,
    pub storm: f32,
    /// Shelter from the east, 0..1.
    pub lee: f32,
    pub lait: f32,
    /// Distances to a river bank and to the sea or lake shore.
    pub river_m: f32,
    pub shore_m: f32,
    /// Whether that shore is the sea's.
    pub sea: bool,
    /// Farmed share of the country, on regional levels.
    pub farmed: f32,
    pub chasm: f32,
    /// Volcanic rock of a crater, its heat, and its mossy shore.
    pub crater: f32,
    pub geothermal: f32,
    pub moss: f32,
    /// Warmth of a city that keeps snow away.
    pub thaw: f32,
    /// Northing in metres: the south is cold.
    pub y: f64,
    /// Two noise fields each at kilometres and below.
    pub broad: [f32; 2],
    pub fine: [f32; 2],
    /// Slow drift of the Frostlands' snow sheets.
    pub drift: f32,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Share of the ground lying under snow, thinning out over hundreds of metres of height and broken
/// by steep rock, wind-swept fronts and drifts behind ridges.
fn snow_share(z: &Zone, s: &Site) -> f32 {
    let frost = z.of(Biome::Frostlands);
    let south = 1.0 - smoothstep(330_000.0, 760_000.0, s.y as f32);
    let line = z.mean(&SNOW_LINE) - 1_050.0 * south * (1.0 - frost) + 2_500.0 * s.thaw;
    let noise = 190.0 * s.broad[0] + 170.0 * s.fine[1];
    let wind = 420.0 * (s.lee - 0.35) - 260.0 * s.storm * (1.0 - s.lee);
    let above = s.height - line + noise + wind;
    let mut snow = smoothstep(-260.0, 620.0, above);
    if frost > 0.0 {
        // Wind-packed sheets lie far below the snow line in the Frostlands.
        let sheet = s.drift
            + 0.55 * smoothstep(90.0, 420.0, s.height)
            + 0.45 * (s.lee - 0.4)
            + 0.16 * s.fine[0];
        snow = snow.max(
            frost
                * smoothstep(0.10, 0.66, sheet)
                * smoothstep(40.0, 110.0, s.height)
                * (1.0 - s.thaw),
        );
    }
    let hold = 1.0 - smoothstep(0.62, 1.55, s.steep + 0.30 * s.fine[0]);
    snow * mix(0.05, 1.0, hold) * (1.0 - smoothstep(0.08, 0.50, s.geothermal))
}

/// Natural ground and its look.
pub fn natural(z: &Zone, s: &Site) -> (Ground, Tone) {
    let (rough1, rough2) = (s.broad[0], s.fine[0]);
    let high = smoothstep(550.0, 1_650.0, s.height + 330.0 * rough1 + 120.0 * rough2);
    let mut w = [0.0f32; 8];
    for (c, &k) in z.weight.iter().enumerate() {
        if k > 0.0 {
            for (w, (l, h)) in w.iter_mut().zip(LOW[c].iter().zip(&HIGH[c])) {
                *w += k * mix(*l, *h, high);
            }
        }
    }
    let green = z.weight[Biome::Shinovar as usize] + z.weight[Biome::NightwatcherValley as usize];
    let horneater = z.weight[Biome::HorneaterPeaks as usize];

    // Patches: every ground prefers its own places.
    let f = [
        0.75 * s.broad[0] + 0.95 * s.fine[0],
        0.75 * s.broad[1] + 0.95 * s.fine[1],
    ];
    for (w, d) in w.iter_mut().zip(&GROUND_DIR) {
        *w *= exp(1.5 * (f[0] * d[0] + f[1] * d[1]));
    }
    let settle = |w: &mut [f32; 8], to: usize, share: f32| {
        w.iter_mut().for_each(|w| *w *= 1.0 - share);
        w[to] += share;
    };
    let sum: f32 = w.iter().sum();
    w.iter_mut().for_each(|w| *w /= sum);

    // Storms leave crem on exposed flats; slopes shed it, then all soil.
    let broken = smoothstep(0.35, 0.95, s.steep + 0.22 * rough2) * (1.0 - 0.7 * green);
    settle(&mut w, SHALE, 0.55 * broken);
    let bare = smoothstep(0.70, 1.35, s.steep - 0.25 * green + 0.30 * rough2);
    let basalt = (horneater * smoothstep(0.1, 0.7, high + 0.3 * rough1)).max(s.crater);
    settle(&mut w, ROCK, 0.92 * bare);
    settle(&mut w, BASALT, (0.85 * bare * basalt).max(0.9 * s.crater));
    if s.moss > 0.0 {
        settle(&mut w, GRASS, s.moss * smoothstep(-0.55, 0.15, rough2));
    }

    // Beaches: low, gentle ground close to the sea.
    if s.sea && s.shore_m < 1_400.0 {
        let reshi = z.weight[Biome::ReshiArchipelago as usize];
        let sandy = (reshi
            + z.weight[Biome::StormCoast as usize]
            + z.weight[IRI]
            + z.weight[Biome::MakabakSteppe as usize]
            + z.weight[Biome::AimianRuins as usize]
            + z.weight[Biome::Shinovar as usize])
            .min(1.0);
        let reach = mix(190.0, 760.0, reshi) * (1.0 + 0.5 * rough2);
        let top = mix(10.0, 26.0, reshi);
        let beach = sandy
            * (1.0 - smoothstep(0.55 * reach, reach, s.shore_m))
            * (1.0 - smoothstep(0.6 * top, top, s.height))
            * (1.0 - smoothstep(0.10, 0.19, s.slope));
        settle(&mut w, SAND, beach);
    }
    let snow = snow_share(z, s);
    settle(&mut w, SNOW, snow);

    // Moss, vines and closed rockbuds, thickest where water gathers and storms do not reach.
    let near_river = 1.0 - smoothstep(150.0, 3_200.0, s.river_m);
    let near_shore = 1.0 - smoothstep(0.0, 6_000.0, s.shore_m);
    let damp = (0.75 * near_river)
        .max(0.45 * near_shore)
        .max(s.lait)
        .max(0.65 * s.lee);
    let moss = z.mean(&FERTILE)
        * smoothstep(
            0.02,
            0.95,
            0.24 + 0.75 * damp - 0.24 * s.storm + 0.34 * s.broad[1] + 0.26 * s.fine[1],
        )
        * (1.0 - 0.75 * high)
        * (1.0 - bare)
        * (1.0 - snow)
        * (1.0 - w[SAND]);
    let farmed = s.farmed * (1.0 - bare) * (1.0 - snow);

    let mut tone = z.regional_tone();
    tone.horneater = tone.horneater.max(s.crater);
    let mut best = 0;
    for (i, &k) in w.iter().enumerate() {
        let g = NATURAL[i];
        tone.rgb += ground_rgb(g) * k;
        tone.rough += ground_roughness(g) * k;
        if k > w[best] {
            best = i;
        }
    }
    let mut ground = NATURAL[best];
    tone.rgb = tone
        .rgb
        .lerp(Vec3::new(0.108, 0.148, 0.066), 0.62 * moss * (1.0 - green));
    // Wind-scoured fronts are pale and clean.
    let scoured = s.storm * (1.0 - s.lee) * (1.0 - snow) * (1.0 - green);
    tone.rgb *= 1.0 + 0.14 * (scoured - 0.35);
    let chasm_floor = smoothstep(0.20, 0.55, s.chasm);
    let mut stay = 1.0;
    for (g, k) in [(Ground::Farmland, farmed), (Ground::ChasmRock, chasm_floor)] {
        if k > 0.0 {
            tone.rgb = tone.rgb.lerp(ground_rgb(g), k);
            tone.rough = mix(tone.rough, ground_roughness(g), k);
            stay *= 1.0 - k;
            if k > 0.5 {
                ground = g;
            }
        }
    }
    tone.rgb *= z.tint().lerp(Vec3::ONE, snow);
    tone.snow = w[SNOW] * stay;
    tone.basalt = w[BASALT] * stay;
    tone.sand = w[SAND] * stay;
    tone.pale = (w[CREM] + w[ROCK]) * stay;
    tone.chasm = chasm_floor;
    (ground, tone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn climate_crosses_region_edges_and_has_a_fallback_offshore() {
        let mut world = crate::tests::synthetic_world();
        let mid = REGION_COLS / 2;
        for (i, r) in world.regions.iter_mut().enumerate() {
            let west = i as u32 % REGION_COLS < mid;
            r.biomes.fill(if west {
                Biome::Shinovar
            } else {
                Biome::StormBarrens
            });
            r.storm_exposure.fill(if west { 0 } else { 255 });
        }
        let climate = Climate::new(&world);
        let at = |dx| {
            let p = DVec2::new(mid as f64 * REGION_SIZE_M + dx, 1_200_000.0);
            climate.at(p).patchy([0.0, 0.0])
        };
        let (a, west) = at(-1.0);
        let (b, east) = at(1.0);
        assert_eq!(
            (west.biome, east.biome),
            (Biome::Shinovar, Biome::StormBarrens)
        );
        assert!((a.storm - 0.5).abs() < 0.005 && (b.storm - a.storm).abs() < 0.001);
        assert!((a.of(Biome::Shinovar) - 0.5).abs() < 0.005);
        let site = Site {
            height: 200.0,
            steep: 0.1,
            slope: 0.02,
            storm: 0.5,
            lee: 0.2,
            lait: 0.0,
            river_m: f32::INFINITY,
            shore_m: 80_000.0,
            sea: false,
            farmed: 0.0,
            chasm: 0.0,
            crater: 0.0,
            geothermal: 0.0,
            moss: 0.0,
            thaw: 0.0,
            y: 1_200_000.0,
            broad: [0.32, 0.19],
            fine: [0.1, -0.5],
            drift: 0.0,
        };
        let tone = |z: Zone| natural(&z, &site).1;
        assert!((tone(a).rgb - tone(b).rgb).length() < 0.0001);
        assert!((tone(at(-100_000.0).0).rgb - tone(at(100_000.0).0).rgb).length() > 0.08);
        for r in &mut world.regions {
            r.biomes.fill(Biome::Ocean);
        }
        let sea = Climate::new(&world).at(DVec2::ZERO).patchy([0.5, -0.7]).0;
        assert_eq!(sea.vegetation().iter().sum::<f32>(), 1.0);
        assert!(tone(sea).rgb.is_finite());
    }

    #[test]
    fn coastal_variants_retain_their_share_in_a_mixed_canopy() {
        let mut zone = Zone::default();
        for i in [
            HERDAZ,
            IRI,
            Biome::StormCoast as usize,
            Biome::ReshiArchipelago as usize,
        ] {
            zone.weight[i] = 0.25;
        }
        let weights = zone.vegetation();
        assert_eq!(weights[Biome::StormCoast as usize], 0.75);
        assert_eq!(weights[Biome::ReshiArchipelago as usize], 0.25);
        assert_eq!(weights.iter().sum::<f32>(), 1.0);
    }

    #[test]
    fn tables_are_shares() {
        for (l, h) in LOW.iter().zip(&HIGH) {
            assert!(
                (l.iter().sum::<f32>() - 1.0).abs() < 1e-4
                    && (h.iter().sum::<f32>() - 1.0).abs() < 1e-4
            );
        }
        for x in [-2.0f32, -0.5, 0.0, 0.7, 2.0] {
            assert!((exp(x) / x.exp() - 1.0).abs() < 0.25, "{x}");
        }
        let mut t = [0.0; Tone::LEN];
        t.iter_mut().enumerate().for_each(|(i, t)| *t = i as f32);
        assert_eq!(Tone::from_array(t).to_array(), t);
    }
}
