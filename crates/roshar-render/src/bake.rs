//! Turns a sampled terrain surface into the texture tiles of one quadtree node, on a worker thread.
//!
//! Everything about the ground that does not change over time is resolved here once per texel:
//! material colour, regional tints, cliff rock, snow, canopy from afar, damp banks, occlusion. The
//! fragment shader only adds light, water motion, weather and close-up detail.
//!
//! All tiles are node-centred: texel `i` of a tile lies exactly on its south-west corner plus
//! `i * texel`, so the first and last content texel coincide with the neighbours'. Gutter texels
//! continue across the border, which makes filtered lookups identical on both sides.

use glam::{DVec2, Vec3};
use roshar_gen::cover::{Tone, ground_rgb, ground_roughness};
use roshar_gen::{
    PAINTED_LODS, SURFACE_CELL, Surface, built_colours, sample_surface, texel_m, tile_texels,
    unresolved_rivers,
};
use roshar_pack::{Biome, Ground, NodeId, WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack};

/// Colour and normal tiles: 3 gutter texels, 129 nodes, 4 gutter texels.
pub const COLOR_SIDE: u32 = 136;
pub const COLOR_GUTTER: u32 = 3;
pub const COLOR_MIPS: u32 = 3;
/// Shore and material tiles at half resolution: 1 + 65 + 2.
pub const AUX_SIDE: u32 = 68;
/// Water colour tiles at quarter resolution: 1 + 33 + 2.
pub const WATER_SIDE: u32 = 36;
/// Vertices along a tile edge.
pub const MESH_SIDE: u32 = 65;

/// Texel index of the first sampled texel relative to the tile corner.
const APRON: i64 = 8;

/// A tile ready for upload.
pub struct BakedTile {
    pub id: NodeId,
    /// sRGB colour and roughness, all mips concatenated.
    pub albedo: Vec<u8>,
    /// Normal x, y, ambient occlusion, canopy; all mips concatenated.
    pub normal: Vec<u8>,
    /// Material id per half-resolution node (never filtered).
    pub ground: Vec<u8>,
    /// Shore distance (+-16 m), rapids, wetness, water depth (0..24 m).
    pub aux: Vec<u8>,
    /// Water colour if there were water here, and how inland (1) or oceanic (0) it is.
    pub water: Vec<u8>,
    /// Own height and height of the parent's surface per vertex.
    pub heights: Vec<[f32; 2]>,
    /// Geothermal, Nightwatcher valley, storm exposure and Purelake weights at the four corners.
    pub corners: [[u8; 4]; 4],
    pub min_z: f32,
    pub max_z: f32,
    /// At least one edge of this mesh or its morph target is 45° or steeper.
    pub cliffs: bool,
    pub has_water: bool,
    /// Deep featureless sea: finer levels would look the same.
    pub open_ocean: bool,
}

impl BakedTile {
    pub fn bytes(&self) -> usize {
        self.albedo.len()
            + self.normal.len()
            + self.ground.len()
            + self.aux.len()
            + self.water.len()
            + self.heights.len() * 8
    }
}

/// Rock or sand under water, for the strip where filtering reaches across the shoreline.
fn bank_ground(b: Biome, ocean: bool) -> Ground {
    match (ocean, b) {
        (
            true,
            Biome::StormCoast | Biome::ReshiArchipelago | Biome::MakabakSteppe | Biome::Shinovar,
        ) => Ground::Sand,
        (true, _) => Ground::Shale,
        (_, Biome::ShatteredPlains) => Ground::ChasmRock,
        (_, Biome::HorneaterPeaks) => Ground::VolcanicRock,
        (_, Biome::AlethiHeartland | Biome::StormBarrens | Biome::Purelake) => Ground::Cremstone,
        _ => Ground::Shale,
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn hash(x: i64, y: i64) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

/// `floor` without the library call that baseline x86-64 needs for it.
fn floor(v: f64) -> i64 {
    let i = v as i64;
    i - (v < i as f64) as i64
}
fn floor2(p: DVec2) -> (i64, i64, glam::Vec2) {
    let (x, y) = (floor(p.x), floor(p.y));
    (
        x,
        y,
        glam::Vec2::new((p.x - x as f64) as f32, (p.y - y as f64) as f32),
    )
}

/// Value noise in `0..1` with features of `wavelength` metres.
fn noise(xy: DVec2, wavelength: f64) -> f32 {
    let (x, y, f) = floor2(xy / wavelength);
    let s = f * f * (3.0 - 2.0 * f);
    let v = |dx, dy| hash(x + dx, y + dy) as f32 / u32::MAX as f32;
    mix(mix(v(0, 0), v(1, 0), s.x), mix(v(0, 1), v(1, 1), s.x), s.y)
}

/// Four octaves of `noise`, mean 0.47.
fn fbm(xy: DVec2, wavelength: f64) -> f32 {
    let mut q = xy;
    let (mut sum, mut amp) = (0.0, 0.5);
    for i in 0..4 {
        sum += amp * noise(q, wavelength);
        q = DVec2::new(q.x * 1.6 - q.y * 1.2, q.x * 1.2 + q.y * 1.6)
            + DVec2::new(13.7, 29.3) * wavelength * (i + 1) as f64;
        amp *= 0.5;
    }
    sum
}

/// Brightness of the ground texture stretched over 32 m, which breaks up flat ground beyond the
/// reach of close-up detail. Layers painted with objects of a real size borrow rock staining.
fn grain(ground: Ground, xy: DVec2, mip: &crate::textures::GrainMip) -> f32 {
    let layer = match ground {
        Ground::Farmland | Ground::Cobble | Ground::Road | Ground::Foundation => {
            Ground::HighlandRock
        }
        g => g,
    };
    let side = mip.side;
    let at = |v: f64| floor(v * side as f64 / 32.0).rem_euclid(side as i64) as usize;
    1.0 + 0.6 * (mip.layers[layer as usize][at(xy.y) * side + at(xy.x)] - 1.0)
}

struct SrgbTable(Vec<u8>);

impl SrgbTable {
    fn new() -> Self {
        Self(
            (0..=4096)
                .map(|i| {
                    let x = (i as f32 / 4096.0).powi(2);
                    let s = if x <= 0.003_130_8 {
                        x * 12.92
                    } else {
                        1.055 * x.powf(1.0 / 2.4) - 0.055
                    };
                    (s * 255.0).round() as u8
                })
                .collect(),
        )
    }
    fn get(&self, linear: f32) -> u8 {
        self.0[(linear.clamp(0.0, 1.0).sqrt() * 4096.0) as usize]
    }
}

fn unorm(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

// The shortest octave of this colour variation is 6.875 km wide.
// Interpolate it on a world-aligned lattice at most 256 m apart. All
// material grain, slope lighting and geometry still use the full grid.
struct ShadeGrid {
    width: usize,
    row: usize,
    samples: Vec<f32>,
}

impl ShadeGrid {
    const STEP: usize = 8;

    fn new(width: usize, height: usize, origin: DVec2, texel: f64) -> Option<Self> {
        if texel * Self::STEP as f64 > 256.0 {
            return None;
        }
        let row = width.div_ceil(Self::STEP) + 1;
        let rows = height.div_ceil(Self::STEP) + 1;
        let mut samples = Vec::with_capacity(row * rows);
        for j in 0..rows {
            for i in 0..row {
                let p = origin + DVec2::new(i as f64, j as f64) * (Self::STEP as f64 * texel);
                samples.push(fbm(p, 55_000.0));
            }
        }
        Some(Self {
            width,
            row,
            samples,
        })
    }

    fn at(&self, index: usize) -> f32 {
        let (x, y) = (index % self.width, index / self.width);
        let i = (y / Self::STEP) * self.row + x / Self::STEP;
        let frac = |x: usize| (x % Self::STEP) as f32 / Self::STEP as f32;
        let along = |i| mix(self.samples[i], self.samples[i + 1], frac(x));
        mix(along(i), along(i + self.row), frac(y))
    }
}

struct Site<'a> {
    s: &'a Surface,
    texel: f32,
    grain: Option<&'static crate::textures::GrainMip>,
    shade: Option<ShadeGrid>,
    /// `s` index of the tile's south-west corner texel.
    origin: usize,
}

impl Site<'_> {
    fn at(&self, x: i64, y: i64) -> usize {
        (self.origin as i64 + y * self.s.width as i64 + x) as usize
    }
}

/// Colour, roughness of dry-to-damp land as seen from this level's usual viewing distance.
fn land_colour(
    site: &Site,
    i: usize,
    ground: Ground,
    tone: &Tone,
    xy: DVec2,
    n: Vec3,
    chasm: f32,
) -> (Vec3, f32) {
    let s = site.s;
    let t = site.texel;
    let z = s.z[i];
    // A level is drawn from about 450 texels away.
    let looks = t * 450.0;
    let far = smoothstep(450.0, 4500.0, looks);

    let mut c = tone.rgb;
    let mut rough = tone.rough;
    let shade = 0.86
        + 0.28
            * site
                .shade
                .as_ref()
                .map_or_else(|| fbm(xy, 55_000.0), |grid| grid.at(i));
    c *= mix(1.0, shade, 0.25 + 0.75 * far);
    if let Some(mip) = site.grain {
        c *= (0.925 + 0.15 * noise(xy, 22.0)) * grain(ground, xy, mip);
    }
    let Tone {
        snow,
        basalt,
        sand,
        chasm: chasm_rock,
        horneater,
        shattered,
        aimia,
        nightwatcher,
        iri,
        ..
    } = *tone;
    let limestone = tone.pale;

    if chasm > 0.0 {
        c = c.lerp(Vec3::new(0.055, 0.052, 0.048), (chasm * 1.15).min(0.85));
    }
    if iri > 0.01 {
        let golden = c * Vec3::new(1.18, 1.06, 0.80) + Vec3::new(0.024, 0.015, 0.002);
        c = c.lerp(golden, iri * (limestone + sand * 0.55).min(1.0) * 0.82);
    }
    let luma = |c: Vec3| c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    if aimia > 0.01 {
        let ash = Vec3::new(0.98, 0.98, 0.95) * luma(c);
        let var = smoothstep(0.42, 0.80, fbm(xy, 40.0));
        let beach = ash.lerp(Vec3::new(0.54, 0.53, 0.49), 0.36 + 0.14 * var);
        let stone = (ash * 0.94).lerp(Vec3::new(0.37, 0.37, 0.35), var * 0.28);
        c = c.lerp(
            stone.lerp(ash * 0.68, chasm_rock).lerp(beach, sand),
            0.78 * aimia,
        );
    }

    let slope = 1.0 - n.z;
    let volcanic = basalt.max(horneater * 0.6 * (1.0 - snow));
    // Frost-shattered rock of the heights is dark and shows wherever the ground is steep.
    let alpine = snow.max(smoothstep(1_500.0, 2_500.0, z));
    if alpine > 0.01 {
        let drift = noise(xy, 40.0) * 0.4 + noise(xy, 900.0) * 0.3 + noise(xy, 17_000.0) * 0.3;
        let shade = Vec3::new(0.84, 0.89, 0.97).lerp(Vec3::new(1.06, 1.05, 1.02), drift);
        c *= Vec3::ONE.lerp(shade, snow);
        // Coarse levels only know smoothed slopes.
        let k = mix(1.0, 0.32, smoothstep(4.0, 10.0, t.log2()));
        let expose = alpine * smoothstep(0.028 * k, 0.17 * k, slope + (0.45 - drift) * 0.10 * k);
        let bare = Vec3::new(0.118, 0.118, 0.130).lerp(Vec3::new(0.052, 0.050, 0.056), volcanic);
        c = c.lerp(bare * (0.78 + 0.42 * drift), expose * 0.86);
        rough = mix(rough, 0.80, expose * 0.85);
    }

    let cliff = smoothstep(0.14, 0.38, slope);
    if cliff > 0.0 {
        let crem = ground_rgb(Ground::Cremstone) * Vec3::new(1.04, 0.96, 0.86);
        let w =
            (0.60 * (1.0 - chasm_rock * 0.55) * mix(0.45, 0.72, shattered) + iri * 0.24).min(0.92);
        // Average of the bedding planes the shader draws close up.
        let beds = Vec3::new(0.975, 0.93, 0.87) * 0.86;
        let mut rock = ground_rgb(Ground::ChasmRock).lerp(crem, w) * beds;
        let golden = rock * Vec3::new(1.24, 1.08, 0.78) + Vec3::new(0.028, 0.018, 0.004);
        rock = rock.lerp(golden, iri * 0.78);
        rock = rock.lerp(Vec3::splat(luma(rock) * 0.88), aimia * 0.85);
        rock = rock.lerp(rock * Vec3::new(0.74, 1.06, 0.80), nightwatcher * 0.45);
        rock = rock.lerp(Vec3::new(0.112, 0.110, 0.114), alpine);
        let mut strength = mix(0.92, 0.65, alpine);
        let mut rock_rough = mix(ground_roughness(Ground::ChasmRock), 0.80, w.max(alpine));
        if volcanic > 0.01 {
            let lava = ground_rgb(Ground::VolcanicRock)
                * Vec3::new(0.54, 0.54, 0.60)
                * (0.76 + 0.36 * fbm(xy, 22.0));
            rock = rock.lerp(lava, volcanic);
            rock_rough = mix(rock_rough, 0.80, volcanic);
            strength = mix(strength, 0.90, volcanic);
        }
        if s.chasm[i] > 0.1 && volcanic < 0.5 {
            // Moss and lichen keep to the damp of a chasm: thick near the floor, in streaks above.
            let near = 1.0 - smoothstep(6.0, 60.0, t);
            let patch = smoothstep(0.42, 0.66, fbm(xy, 9.0) * 0.7 + noise(xy, 2.3) * 0.3);
            let deep = smoothstep(0.25, 0.95, s.chasm[i]);
            let moss = Vec3::new(0.120, 0.150, 0.062)
                .lerp(Vec3::new(0.175, 0.125, 0.070), noise(xy, 31.0) * 0.5);
            rock = (rock * 1.25).lerp(moss, near * deep * (0.18 + 0.50 * patch));
        }
        c = c.lerp(rock, cliff * strength);
        rough = mix(rough, rock_rough, cliff * 0.85);
    }

    if s.chasm[i] > 0.85 && cliff < 1.0 && volcanic < 0.5 {
        // The floor is crem that has settled out of the floods, with moss where it stays wet.
        let near = (1.0 - smoothstep(6.0, 60.0, t)) * smoothstep(0.85, 0.96, s.chasm[i]);
        let mud = Vec3::new(0.225, 0.158, 0.092) * (0.80 + 0.40 * fbm(xy, 14.0));
        c = c.lerp(mud, near * (1.0 - cliff) * 0.80);
        let patch = smoothstep(0.52, 0.70, fbm(xy, 11.0) * 0.6 + noise(xy, 1.7) * 0.4);
        c = c.lerp(Vec3::new(0.105, 0.150, 0.050), near * patch * 0.65);
    }

    // Plants too far away to be drawn one by one.
    let canopy = s.canopy[i];
    if canopy > 0.02 {
        let base = Vec3::new(0.16, 0.22, 0.13).lerp(Vec3::new(0.09, 0.22, 0.07), tone.shin);
        // The closed forest of the Valley: crowns with dark gaps between them.
        let crowns =
            0.55 + 0.75 * smoothstep(0.25, 0.70, noise(xy, 11.0) * 0.6 + noise(xy, 31.0) * 0.4);
        let wood =
            Vec3::new(0.150, 0.285, 0.036) * mix(0.95, crowns, 1.0 - smoothstep(6.0, 24.0, t));
        let tint = base.lerp(wood, nightwatcher);
        let afar = smoothstep(140.0, 650.0, looks) * mix(0.48, 1.0, nightwatcher);
        let floor = nightwatcher * 0.34 * (1.0 - smoothstep(140.0, 420.0, looks));
        c = c.lerp(
            tint,
            (canopy * (afar + floor)).clamp(0.0, mix(0.72, 0.94, nightwatcher)),
        );
    }

    // Settled land and cities on regional levels.
    let pop = s.population[i];
    let regional = smoothstep(48.0, 256.0, t);
    if pop > 0.12 && regional > 0.0 {
        let patch = smoothstep(0.12, 0.75, pop) * 0.30 * regional * (1.0 - snow);
        c = c.lerp(
            c * Vec3::new(1.10, 1.02, 0.86) + Vec3::new(0.032, 0.025, 0.014),
            patch,
        );
        c += Vec3::new(0.10, 0.075, 0.038)
            * smoothstep(0.55, 0.95, pop)
            * smoothstep(45.0, 550.0, t);
    }

    // Damp banks and basins.
    let shore = s.shore_m[i];
    let banks = 1.0 - smoothstep(16.0, 64.0, t);
    let mut wet = s.wetness[i].max(smoothstep(-9.0, -0.15, shore) * banks) * (1.0 - snow * 0.85);
    // Water does not stand on the walls of a chasm, and little of the sky is mirrored on its floor.
    wet *= 1.0 - 0.55 * smoothstep(0.85, 0.96, s.chasm[i]) * (shore < -2.0) as u8 as f32;
    wet *= 1.0 - 0.75 * cliff * smoothstep(0.1, 0.4, s.chasm[i]);
    if wet > 0.01 {
        let level = smoothstep(0.24, 0.74, n.z);
        let gravel = smoothstep(-5.5, -0.15, shore)
            * banks
            * level
            * (1.0 - horneater * 0.75)
            * (1.0 - snow);
        c = c.lerp(Vec3::new(0.145, 0.138, 0.124), gravel * 0.42);
        c = c.lerp(
            Vec3::new(0.065, 0.095, 0.075),
            horneater * smoothstep(0.22, 0.82, wet) * 0.32,
        );
        c *= mix(1.0, 0.54, wet * mix(0.62, 1.0, level));
        let film = 1.0 - smoothstep(0.04, 0.22, slope);
        rough = mix(rough, mix(0.42, 0.18, film), wet * level * 0.86);
    }
    (c, rough)
}

/// Colour of the water body at a texel and whether it is inland.
fn water_colour(s: &Surface, i: usize, xy: DVec2) -> (Vec3, f32) {
    let (biome, ground, z) = (s.biome[i], s.ground[i], s.z[i]);
    let (x, y) = (xy.x as f32, xy.y as f32);
    let ocean = ground == Ground::Ocean
        || (ground != Ground::PurelakeWater
            && biome != Biome::Purelake
            && (biome == Biome::Ocean || z < 0.6));
    if !ocean {
        let c = match biome {
            Biome::Purelake => Vec3::new(0.058, 0.226, 0.258),
            // What the storms leave in the chasms is murky with crem.
            _ if s.chasm[i] > 0.7 => Vec3::new(0.046, 0.043, 0.028),
            _ => {
                let shore = s.shore_m[i].max(0.0);
                let shallow = 1.0 - smoothstep(0.0, 4.5, shore);
                Vec3::new(0.038, 0.137, 0.157)
                    .lerp(Vec3::new(0.074, 0.168, 0.156), shallow * 0.48)
                    .lerp(
                        Vec3::new(0.018, 0.078, 0.132),
                        0.75 * smoothstep(5.0, 16.0, shore),
                    )
                    .lerp(
                        Vec3::new(0.022, 0.135, 0.108),
                        smoothstep(0.45, 0.75, s.tone[i].horneater),
                    )
            }
        };
        return (c, 1.0);
    }
    let reshi_geo = smoothstep(1_980_000.0, 2_220_000.0, y)
        * (1.0 - smoothstep(2_850_000.0, 3_250_000.0, y))
        * smoothstep(1_600_000.0, 2_050_000.0, x)
        * (1.0 - smoothstep(3_200_000.0, 3_550_000.0, x));
    let reshi = reshi_geo.max(s.tone[i].reshi);
    let aimia = ((1.0 - smoothstep(560_000.0, 740_000.0, x))
        * smoothstep(950_000.0, 1_120_000.0, y)
        * (1.0 - smoothstep(1_620_000.0, 1_780_000.0, y)))
    .max(s.tone[i].aimia);
    let depth = (-z).max(0.0);
    let shelf = 0.68 * (-depth * mix(0.020, 0.015, reshi)).exp() + 0.32 * (-depth * 0.0060).exp();
    // Only the geographic tint extends beyond the world grid in water.wgsl.
    // The nearest island influences the shelf, never the deep ocean.
    let deep = Vec3::new(0.014, 0.052, 0.125).lerp(Vec3::new(0.014, 0.060, 0.139), reshi_geo);
    let shallow = Vec3::new(0.026, 0.118, 0.158)
        .lerp(Vec3::new(0.030, 0.165, 0.200), reshi)
        .lerp(Vec3::new(0.022, 0.068, 0.088), aimia * 0.85);
    let mut c = deep.lerp(shallow, shelf);
    let shoal = (1.0 - smoothstep(1.2, 18.0, depth)) * reshi;
    if shoal > 0.0 {
        let reef = smoothstep(0.32, 0.72, fbm(xy, 36.0));
        let aqua = Vec3::new(0.040, 0.205, 0.235).lerp(Vec3::new(0.088, 0.255, 0.245), reef);
        c = c.lerp(aqua, shoal * 0.82);
    }
    let reef = (1.0 - smoothstep(1.5, 22.0, depth)) * aimia;
    if reef > 0.0 {
        let heads = smoothstep(0.44, 0.66, fbm(xy, 90.0) * 0.62 + fbm(xy, 21.0) * 0.38);
        c = c.lerp(Vec3::new(0.010, 0.020, 0.026), reef * heads * 0.45);
    }
    (c, 0.0)
}

/// Regional relief is exaggerated for shading only: true slopes at kilometre scale look flat.
fn relief_gain(texel: f32) -> f32 {
    1.0 + 4.0 * smoothstep(5.5, 12.0, texel.log2())
}

/// Height on the triangles of a square of side 1 split from its south-west to north-east corner,
/// the way the tile mesh is built.
pub(crate) fn on_triangles([a, b, c, d]: [f32; 4], fx: f32, fy: f32) -> f32 {
    // Weights, not differences: along an edge only its two ends count, so neighbours agree exactly.
    if fx >= fy {
        a * (1.0 - fx) + b * (fx - fy) + d * fy
    } else {
        a * (1.0 - fy) + c * (fy - fx) + d * fx
    }
}

/// Heights as drawn. Open sea is a flat plane above its bed. Land is smoothed over one texel:
/// sheer walls are finer than any grid, and sampling them pointwise leaves saw-toothed rims. The
/// outermost ring of texels is not valid.
fn surface_heights(s: &Surface) -> Vec<f32> {
    let w = s.width;
    let raw: Vec<f32> =
        s.z.iter()
            .zip(&s.ground)
            .map(|(&z, &g)| if g == Ground::Ocean { z.max(0.0) } else { z })
            .collect();
    let mut out = raw.clone();
    for y in 1..s.height - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if !s.ground[i].is_water() {
                let row = |i: usize| raw[i - 1] + 2.0 * raw[i] + raw[i + 1];
                out[i] = (row(i - w) + 2.0 * row(i) + row(i + w)) / 16.0;
            }
        }
    }
    out
}

/// Bakes tiles from any thread, remembering the heights of recent ones: their children need them.
pub struct Baker {
    pub(crate) world: std::sync::Arc<WorldPack>,
    /// Counts the changes of the world.
    pub version: u64,
    /// LOD 0 already lives in a continuous height map. About 1 MB.
    regions: Vec<f32>,
    recent: std::sync::Mutex<Recent>,
}

#[derive(Default)]
struct Recent {
    heights: std::collections::HashMap<NodeId, std::sync::Arc<[f32]>>,
    order: std::collections::VecDeque<NodeId>,
}

/// Remembered height grids of 17 KB each.
const RECENT: usize = 1024;

impl Baker {
    pub fn new(world: std::sync::Arc<WorldPack>) -> Self {
        Self {
            world,
            version: 0,
            regions: Vec::new(),
            recent: Default::default(),
        }
    }

    pub fn with_regions(mut self, maps: &WorldMaps) -> Self {
        self.regions = maps.heights.iter().map(|z| z[0]).collect();
        self
    }

    /// A baker of the same ground with other things on it.
    pub fn for_world(&self, world: std::sync::Arc<WorldPack>) -> Self {
        Self {
            world,
            version: self.version + 1,
            regions: self.regions.clone(),
            recent: Default::default(),
        }
    }

    pub fn bake(&self, id: NodeId, cancelled: &dyn Fn() -> bool) -> Option<BakedTile> {
        self.bake_reusing(id, None, cancelled)
    }

    pub fn bake_reusing(
        &self,
        id: NodeId,
        spare: Option<BakedTile>,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<BakedTile> {
        let parent = if id.lod == 1 && !self.regions.is_empty() {
            Some(ParentHeights::cut(&self.regions, id, true))
        } else {
            let known = id
                .parent()
                .and_then(|p| self.recent.lock().ok()?.heights.get(&p).cloned());
            match known {
                Some(z) => Some(ParentHeights::cut(&z, id, false)),
                None => parent_heights(&self.world, id, cancelled)?,
            }
        };
        let tile = bake_with(&self.world, id, parent, spare, cancelled)?;
        if id.lod < roshar_gen::TILE_MAX_LOD {
            // Copy outside the lock. Other workers need it for parent lookups.
            let z = tile.heights.iter().map(|h| h[0]).collect();
            let mut r = self.recent.lock().expect("height cache");
            if r.heights.insert(id, z).is_none() {
                r.order.push_back(id);
            }
            if r.order.len() > RECENT
                && let Some(old) = r.order.pop_front()
            {
                r.heights.remove(&old);
            }
        }
        Some(tile)
    }
}

/// Bake a tile, or `None` if `cancelled` became true.
pub fn bake_tile(world: &WorldPack, id: NodeId, cancelled: &dyn Fn() -> bool) -> Option<BakedTile> {
    bake_with(
        world,
        id,
        parent_heights(world, id, cancelled)?,
        None,
        cancelled,
    )
}

fn bake_with(
    world: &WorldPack,
    id: NodeId,
    parent: Option<ParentHeights>,
    spare: Option<BakedTile>,
    cancelled: &dyn Fn() -> bool,
) -> Option<BakedTile> {
    let n = tile_texels(id.lod) as i64;
    let texel = texel_m(id.lod);
    let t = texel as f32;
    let corner = (id.x as i64 * n, id.y as i64 * n);
    let cells = n as usize / SURFACE_CELL + 5;
    let s = sample_surface(
        world,
        id.lod,
        (corner.0 - APRON, corner.1 - APRON),
        (cells, cells),
        cancelled,
    )?;
    let world_xy =
        |x: i64, y: i64| DVec2::new((corner.0 + x) as f64, (corner.1 + y) as f64) * texel;
    let site = Site {
        s: &s,
        texel: t,
        grain: crate::textures::ground_grain(t),
        shade: ShadeGrid::new(s.width, s.height, world_xy(-APRON, -APRON), texel),
        origin: APRON as usize * s.width + APRON as usize,
    };

    let built = (PAINTED_LODS.contains(&id.lod))
        .then(|| {
            built_colours(
                world,
                world_xy(-APRON, -APRON) - 0.5 * texel,
                texel,
                s.width,
            )
        })
        .flatten();
    let rivers = unresolved_rivers(
        world,
        world_xy(-APRON, -APRON) - 0.5 * texel,
        texel,
        s.width,
    );
    // Close by, the houses themselves are looked at, and what is between them.
    let painted = smoothstep(2.0, 8.0, t);
    if cancelled() {
        return None;
    }

    let z = surface_heights(&s);
    let side = COLOR_SIDE as i64 - 128 + n;
    let g = COLOR_GUTTER as i64;
    let gain = relief_gain(t);
    let w = s.width;
    let mut colour = Vec::with_capacity((side * side) as usize);
    let mut normal = Vec::with_capacity((side * side) as usize);
    for y in -g..side - g {
        if y % 16 == 0 && cancelled() {
            return None;
        }
        for x in -g..side - g {
            let i = site.at(x, y);
            let slope = |gain: f32| {
                let k = 0.5 * gain / t;
                Vec3::new((z[i - 1] - z[i + 1]) * k, (z[i - w] - z[i + w]) * k, 1.0).normalize()
            };
            let ring = |r: usize| {
                let avg = 0.25 * (z[i - r] + z[i + r] + z[i - r * w] + z[i + r * w]);
                (z[i] - avg) / (r as f32 * t) * 2.5 * gain
            };
            let ao = 0.85 + 0.16 * ring(1).clamp(-0.8, 0.5) + 0.36 * ring(4).clamp(-0.8, 0.4);
            let (n_true, n_shade) = (slope(1.0), slope(gain));

            let (ground, tone) = land_ground(&site, x, y);
            let xy = world_xy(x, y);
            // Fine texels show the rock of the walls and floors themselves.
            let chasm = s.chasm[i] * smoothstep(3.0, 18.0, t);
            let (rgb, rough) = land_colour(&site, i, ground, &tone, xy, n_true, chasm);
            // Under the sky, as bright as the water of wider rivers looks.
            let water = rivers.as_ref().map_or(0.0, |r| r[i].min(1.0).powf(0.7));
            let rgb = rgb.lerp(Vec3::new(0.025, 0.12, 0.20), water);
            let (rgb, rough) = match built.as_ref().map(|b| b[i]) {
                Some([r, g, b, share]) if share > 0.0 => {
                    let k = share * painted;
                    // Dark roofs and lit walls, which a texel is too wide to tell apart.
                    let (x, y, _) = floor2(xy / texel + 0.5);
                    let own = hash(x, y) as f32 / u32::MAX as f32 - 0.5;
                    let speckle = 1.0 + own * mix(1.1, 0.45, smoothstep(5.0, 7.0, t.log2()));
                    (
                        rgb.lerp(Vec3::new(r, g, b) * speckle, k),
                        mix(rough, 0.8, k),
                    )
                }
                _ => (rgb, rough),
            };
            colour.push(rgb.extend(rough));
            normal.push(glam::Vec4::new(
                n_shade.x * 0.5 + 0.5,
                n_shade.y * 0.5 + 0.5,
                ao.clamp(0.30, 1.0),
                s.canopy[i],
            ));
        }
    }

    static TABLE: std::sync::LazyLock<SrgbTable> = std::sync::LazyLock::new(SrgbTable::new);
    let table = &*TABLE;
    let (mut albedo, mut normals, mut ground, mut aux, mut water, mut heights) = spare
        .map(|t| (t.albedo, t.normal, t.ground, t.aux, t.water, t.heights))
        .unwrap_or_default();
    encode_mips(&mut albedo, colour, side as usize, |v| {
        [table.get(v.x), table.get(v.y), table.get(v.z), unorm(v.w)]
    });
    encode_mips(&mut normals, normal, side as usize, |v| {
        [v.x, v.y, v.z, v.w].map(unorm)
    });

    // Half-resolution shore and material tiles.
    let half = n / 2;
    ground.clear();
    aux.clear();
    let nodes = (half + 4).pow(2) as usize;
    ground.reserve(nodes);
    aux.reserve(nodes * 4);
    let mut has_water = false;
    for y in -1..=half + 2 {
        for x in -1..=half + 2 {
            let i = site.at(x * 2, y * 2);
            ground.push(land_ground(&site, x * 2, y * 2).0 as u8);
            // The distance must agree with the material even where it is finer than a texel.
            let water = s.ground[i].is_water();
            let least = if t < 2.0 { 0.05 } else { (0.3 * t).min(8.0) };
            let shore = if water {
                s.shore_m[i].max(least)
            } else {
                s.shore_m[i].min(-least)
            };
            has_water |= shore > -6.0;
            aux.extend([
                unorm(shore / 32.0 + 0.5),
                unorm(s.flow[i]),
                unorm(s.wetness[i]),
                unorm((-s.z[i]).max(0.0) / 24.0),
            ]);
        }
    }
    let quarter = n / 4;
    water.clear();
    water.reserve((quarter + 4).pow(2) as usize * 4);
    for y in -1..=quarter + 2 {
        for x in -1..=quarter + 2 {
            let (c, inland) = water_colour(&s, site.at(x * 4, y * 4), world_xy(x * 4, y * 4));
            // Square-root encoding keeps dark sea free of banding.
            water.extend([
                unorm(c.x.sqrt()),
                unorm(c.y.sqrt()),
                unorm(c.z.sqrt()),
                unorm(inland),
            ]);
        }
    }

    let quads = n / 2;
    let own = |x: i64, y: i64| z[site.at(x * 2, y * 2)];
    heights.clear();
    heights.reserve((quads + 1).pow(2) as usize);
    let (mut min_z, mut max_z) = (f32::MAX, f32::MIN);
    for y in 0..=quads {
        for x in 0..=quads {
            let h = own(x, y);
            let p = parent.as_ref().map_or(h, |p| p.at(x, y, quads));
            min_z = min_z.min(h).min(p);
            max_z = max_z.max(h).max(p);
            heights.push([h, p]);
        }
    }

    let corners = [(0, 0), (n, 0), (0, n), (n, n)].map(|(x, y)| {
        let i = site.at(x, y);
        [
            unorm(s.tone[i].horneater),
            unorm(s.tone[i].nightwatcher),
            unorm(s.storm[i]),
            if s.biome[i] == Biome::Purelake {
                255
            } else {
                unorm(s.tone[i].reshi)
            },
        ]
    });
    let open_ocean = s.ground.iter().all(|&g| g == Ground::Ocean) && s.z.iter().all(|&z| z < -30.0);
    let step = (id.size_m() / quads as f64) as f32;
    let cliffs = max_z - min_z >= step && steep_edges(&heights, (quads + 1) as usize, step);
    Some(BakedTile {
        id,
        albedo,
        normal: normals,
        ground,
        aux,
        water,
        heights,
        corners,
        min_z,
        max_z,
        cliffs,
        has_water,
        open_ocean,
    })
}

fn steep_edges(heights: &[[f32; 2]], side: usize, step: f32) -> bool {
    let steep =
        |a: &[f32; 2], b: &[f32; 2]| (a[0] - b[0]).abs() >= step || (a[1] - b[1]).abs() >= step;
    heights
        .iter()
        .zip(&heights[side..])
        .any(|(a, b)| steep(a, b))
        || heights
            .chunks_exact(side)
            .any(|row| row.windows(2).any(|p| steep(&p[0], &p[1])))
}

/// Material and look at a texel; under water, those of the nearest bank.
fn land_ground(site: &Site, x: i64, y: i64) -> (Ground, Tone) {
    let s = site.s;
    let i = site.at(x, y);
    let g = s.ground[i];
    if !g.is_water() {
        return (g, s.tone[i]);
    }
    [
        (1, 0),
        (0, 1),
        (-1, 0),
        (0, -1),
        (1, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
    ]
    .iter()
    .map(|&(dx, dy)| site.at(x + dx, y + dy))
    .find(|&k| !s.ground[k].is_water())
    .map(|k| (s.ground[k], s.tone[k]))
    .unwrap_or_else(|| {
        let bank = bank_ground(s.biome[i], g == Ground::Ocean);
        (bank, s.tone[i].covered(bank))
    })
}

fn encode_mips(
    out: &mut Vec<u8>,
    mut level: Vec<glam::Vec4>,
    mut side: usize,
    encode: impl Fn(glam::Vec4) -> [u8; 4],
) {
    out.clear();
    out.reserve(level.len() * 16 / 3);
    for mip in 0..COLOR_MIPS {
        if mip > 0 {
            let half = side / 2;
            // The first input for pixel i is always at or after i.
            for i in 0..half * half {
                let p = i / half * 2 * side + i % half * 2;
                level[i] = (level[p] + level[p + 1] + level[p + side] + level[p + side + 1]) * 0.25;
            }
            level.truncate(half * half);
            side = half;
        }
        level.iter().for_each(|&v| out.extend(encode(v)));
    }
}

/// Vertex heights of the parent tile over one child.
struct ParentHeights {
    /// Parent quads along the child's edge.
    quads: i64,
    z: Vec<f32>,
}

impl ParentHeights {
    /// Cut one quadrant from an individual parent or from the stitched
    /// region map. Region parents have 32 quads, detail parents have 64.
    fn cut(z: &[f32], child: NodeId, stitched: bool) -> Self {
        let quads = (tile_texels(child.lod - 1) / 4) as usize;
        let (stride, x, y) = if stitched {
            (world_map_size(2).0 as usize, child.x, child.y)
        } else {
            (quads * 2 + 1, child.x & 1, child.y & 1)
        };
        let offset = (y as usize * stride + x as usize) * quads;
        let row = |j| z[offset + j * stride..][..=quads].iter().copied();
        Self {
            quads: quads as i64,
            z: (0..=quads).flat_map(row).collect(),
        }
    }

    /// The parent's surface at child vertex (`x`, `y`) of `child_quads` per edge.
    fn at(&self, x: i64, y: i64, child_quads: i64) -> f32 {
        let step = child_quads / self.quads;
        let (px, py) = (
            (x / step).min(self.quads - 1),
            (y / step).min(self.quads - 1),
        );
        let v = |dx: i64, dy: i64| self.z[((py + dy) * (self.quads + 1) + px + dx) as usize];
        let f = |a: i64, p: i64| (a - p * step) as f32 / step as f32;
        on_triangles([v(0, 0), v(1, 0), v(0, 1), v(1, 1)], f(x, px), f(y, py))
    }
}

/// `Some(None)` for LOD 0, which has no parent.
fn parent_heights(
    world: &WorldPack,
    id: NodeId,
    cancelled: &dyn Fn() -> bool,
) -> Option<Option<ParentHeights>> {
    let Some(parent) = id.parent() else {
        return Some(None);
    };
    let half = tile_texels(parent.lod) as i64 / 2;
    let apron = SURFACE_CELL as i64;
    let cells = half as usize / SURFACE_CELL + 3;
    let s = sample_surface(
        world,
        parent.lod,
        (id.x as i64 * half - apron, id.y as i64 * half - apron),
        (cells, cells),
        cancelled,
    )?;
    let quads = half / 2;
    let heights = surface_heights(&s);
    let z = (0..=quads)
        .flat_map(|y| (0..=quads).map(move |x| (x, y)))
        .map(|(x, y)| heights[((y * 2 + apron) * s.width as i64 + x * 2 + apron) as usize])
        .collect();
    Some(Some(ParentHeights { quads, z }))
}

/// Whole-world maps assembled from all LOD 0 regions. They share texels on region borders, so they
/// need no gutters.
pub struct WorldMaps {
    /// `(20 * 64 + 1) x (12 * 64 + 1)`, one mip.
    pub albedo: Vec<u8>,
    pub normal: Vec<u8>,
    /// Half that resolution.
    pub aux: Vec<u8>,
    pub heights: Vec<[f32; 2]>,
    /// A quarter of it.
    pub water: Vec<u8>,
    /// Per region: height range and corner weights.
    pub regions: Vec<(f32, f32, [[u8; 4]; 4])>,
}

pub fn world_map_size(step: u32) -> (u32, u32) {
    let n = roshar_gen::REGION_TEXELS / step;
    (
        roshar_pack::REGION_COLS * n + 1,
        roshar_pack::REGION_ROWS * n + 1,
    )
}

pub fn bake_world(world: &WorldPack) -> WorldMaps {
    use rayon::prelude::*;
    let cols = roshar_pack::REGION_COLS;
    let tiles: Vec<BakedTile> = (0..roshar_pack::REGION_COUNT as u32)
        .into_par_iter()
        .map(|i| bake_tile(world, NodeId::new(0, i % cols, i / cols), &|| false).unwrap())
        .collect();
    stitch_world(&tiles)
}

/// The maps of the world from the tiles of all its regions, in order.
pub(crate) fn stitch_world(tiles: &[BakedTile]) -> WorldMaps {
    let cols = roshar_pack::REGION_COLS;
    debug_assert!(
        (WORLD_WIDTH_M / WORLD_HEIGHT_M - cols as f64 / roshar_pack::REGION_ROWS as f64).abs()
            < 1e-9
    );

    /// Copy the content texels of every tile into one map.
    fn stitch<T: Copy + Default>(
        tiles: &[BakedTile],
        step: u32,
        gutters: (usize, usize),
        per_texel: usize,
        data: impl Fn(&BakedTile) -> &[T],
    ) -> Vec<T> {
        let (w, h) = world_map_size(step);
        let n = (roshar_gen::REGION_TEXELS / step) as usize;
        let side = n + 1 + gutters.0 + gutters.1;
        let mut out = vec![T::default(); (w * h) as usize * per_texel];
        for t in tiles {
            let src = data(t);
            for y in 0..=n {
                let from = ((y + gutters.0) * side + gutters.0) * per_texel;
                let to = ((t.id.y as usize * n + y) * w as usize + t.id.x as usize * n) * per_texel;
                let len = (n + 1) * per_texel;
                out[to..to + len].copy_from_slice(&src[from..from + len]);
            }
        }
        out
    }
    let g = COLOR_GUTTER as usize;
    WorldMaps {
        albedo: stitch(tiles, 1, (g, g + 1), 4, |t| &t.albedo),
        normal: stitch(tiles, 1, (g, g + 1), 4, |t| &t.normal),
        aux: stitch(tiles, 2, (1, 2), 4, |t| &t.aux),
        heights: stitch(tiles, 2, (0, 0), 1, |t| &t.heights),
        water: stitch(tiles, 4, (1, 2), 4, |t| &t.water),
        regions: tiles
            .iter()
            .map(|t| (t.min_z, t.max_z, t.corners))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cliff_check_includes_morph_targets_and_respects_row_ends() {
        let mut mesh = [[0.0, 0.0], [0.6, 0.0], [1.2, 0.0]].repeat(3);
        assert!(!steep_edges(&mesh, 3, 1.0));
        mesh[4][1] = -1.0;
        assert!(steep_edges(&mesh, 3, 1.0));
        mesh[4] = [3.0, 0.0];
        assert!(steep_edges(&mesh, 3, 1.0));
    }

    use crate::real_world;
    use rayon::prelude::*;

    fn bake(w: &WorldPack, id: NodeId) -> BakedTile {
        bake_tile(w, id, &|| false).unwrap()
    }
    fn node_at(p: DVec2, lod: u8) -> NodeId {
        let s = NodeId::new(lod, 0, 0).size_m();
        NodeId::new(lod, (p.x / s) as u32, (p.y / s) as u32)
    }

    #[test]
    fn broad_shade_error_is_below_an_albedo_code_step() {
        let mut error = 0.0f32;
        for t in [32.0, 16.0, 4.0, 0.5] {
            for origin in [DVec2::splat(-256.0), DVec2::new(4_239_136.0, 1_369_600.0)] {
                let grid = ShadeGrid::new(148, 148, origin, t).unwrap();
                for i in 0..148 * 148 {
                    let p = origin + DVec2::new((i % 148) as f64, (i / 148) as f64) * t;
                    error = error.max(0.28 * (fbm(p, 55_000.0) - grid.at(i)).abs());
                }
            }
        }
        assert!(error < 0.0002, "relative albedo gain off by {error}");
    }

    #[test]
    fn uploaded_tile_storage_can_be_reused_across_lods() {
        let Some(world) = real_world() else { return };
        let baker = Baker::new(world);
        let old = baker
            .bake(node_at(DVec2::splat(500_000.), 3), &|| false)
            .unwrap();
        let base = old.albedo.as_ptr();
        let id = node_at(baker.world.settlements[0].pos, 12);
        let fresh = bake(&baker.world, id);
        let reused = baker.bake_reusing(id, Some(old), &|| false).unwrap();
        assert_eq!(base, reused.albedo.as_ptr());
        assert_eq!(fresh.id, reused.id);
        assert_eq!(fresh.heights, reused.heights);
        assert_eq!(fresh.albedo, reused.albedo);
        assert_eq!(fresh.normal, reused.normal);
        assert_eq!(fresh.ground, reused.ground);
        assert_eq!(fresh.aux, reused.aux);
        assert_eq!(fresh.water, reused.water);
    }

    /// Texture lookups on a shared border must read equal texels in both tiles, gutters included.
    #[test]
    fn neighbouring_tiles_share_border_texels_in_every_texture() {
        let Some(world) = real_world() else { return };
        for (i, s) in world.settlements.iter().enumerate() {
            let id = node_at(s.pos, 1 + (i % 12) as u8);
            let a = bake(&world, id);
            for (b, east) in [
                (bake(&world, NodeId::new(id.lod, id.x + 1, id.y)), true),
                (bake(&world, NodeId::new(id.lod, id.x, id.y + 1)), false),
            ] {
                let check =
                    |x: &[u8], y: &[u8], side: usize, content: usize, bytes: usize, what: &str| {
                        // Columns `content..side` of `a` lie on columns `0..side - content` of `b`.
                        for v in 0..side {
                            for u in 0..side - content {
                                let (p, q) = if east {
                                    (v * side + content + u, v * side + u)
                                } else {
                                    ((content + u) * side + v, u * side + v)
                                };
                                let (p, q) = (&x[p * bytes..][..bytes], &y[q * bytes..][..bytes]);
                                // Each tile adds up its buildings from its own corner, which
                                // may round the last bit of a painted colour differently.
                                let painted =
                                    what.starts_with("albedo") && PAINTED_LODS.contains(&id.lod);
                                let off = p.iter().zip(q).map(|(p, q)| p.abs_diff(*q)).max();
                                assert!(
                                    off <= Some(painted as u8),
                                    "{what} of {id:?} east {east} at {u},{v}: {p:?} and {q:?}"
                                );
                            }
                        }
                    };
                let c = COLOR_SIDE as usize;
                check(
                    &a.albedo[..c * c * 4],
                    &b.albedo[..c * c * 4],
                    c,
                    128,
                    4,
                    "albedo",
                );
                check(
                    &a.normal[..c * c * 4],
                    &b.normal[..c * c * 4],
                    c,
                    128,
                    4,
                    "normal",
                );
                // Mips are only shared as far as whole blocks are.
                let (m, o) = (c / 2, c * c * 4);
                check(
                    &a.albedo[o..][..m * m * 4],
                    &b.albedo[o..][..m * m * 4],
                    m,
                    64,
                    4,
                    "albedo mip 1",
                );
                check(&a.ground, &b.ground, AUX_SIDE as usize, 64, 1, "material");
                check(&a.aux, &b.aux, AUX_SIDE as usize, 64, 4, "shore");
                check(&a.water, &b.water, WATER_SIDE as usize, 32, 4, "water");
                for v in 0..65usize {
                    let (p, q) = if east {
                        (v * 65 + 64, v * 65)
                    } else {
                        (64 * 65 + v, v)
                    };
                    assert_eq!(
                        a.heights[p].map(f32::to_bits),
                        b.heights[q].map(f32::to_bits),
                        "{id:?}"
                    );
                }
            }
        }
    }

    /// A fully morphed tile must lie exactly on its parent's triangles.
    #[test]
    fn morph_target_is_the_parents_surface() {
        let Some(world) = real_world() else { return };
        for (i, s) in world.settlements.iter().enumerate() {
            let child = node_at(s.pos, 2 + (i % 11) as u8);
            let parent = child.parent().unwrap();
            let (c, p) = (bake(&world, child), bake(&world, parent));
            let (ox, oy) = ((child.x & 1) as usize * 32, (child.y & 1) as usize * 32);
            for y in 0..65usize {
                for x in 0..65usize {
                    let (px, py) = ((x / 2).min(31), (y / 2).min(31));
                    let v = |dx: usize, dy: usize| p.heights[(oy + py + dy) * 65 + ox + px + dx][0];
                    let want = on_triangles(
                        [v(0, 0), v(1, 0), v(0, 1), v(1, 1)],
                        (x - px * 2) as f32 / 2.0,
                        (y - py * 2) as f32 / 2.0,
                    );
                    assert_eq!(
                        c.heights[y * 65 + x][1].to_bits(),
                        want.to_bits(),
                        "{child:?} {x},{y}"
                    );
                }
            }
        }
    }

    #[test]
    fn stitched_and_individual_regions_give_the_same_parent_heights() {
        let (w, h) = world_map_size(2);
        let map = (0..w * h).map(|k| k as f32).collect::<Vec<_>>();
        let side = roshar_gen::REGION_TEXELS as usize / 2;
        for (x, y) in [
            (0, 0),
            (3, 7),
            (roshar_pack::REGION_COLS - 1, roshar_pack::REGION_ROWS - 1),
        ] {
            let tile: Vec<f32> = (0..=side)
                .flat_map(|j| {
                    let i = (y as usize * side + j) * w as usize + x as usize * side;
                    map[i..][..=side].iter().copied()
                })
                .collect();
            for dy in 0..2 {
                for dx in 0..2 {
                    let child = NodeId::new(1, x * 2 + dx, y * 2 + dy);
                    assert_eq!(
                        ParentHeights::cut(&map, child, true).z,
                        ParentHeights::cut(&tile, child, false).z
                    );
                }
            }
        }
    }

    /// Reusing a finished parent must not change a child.
    #[test]
    fn remembered_parents_give_identical_tiles() {
        let Some(world) = real_world() else { return };
        let baker = Baker::new(world);
        for (i, s) in baker.world.settlements.iter().enumerate().step_by(4) {
            let child = node_at(s.pos, 1 + (i / 4 % 12) as u8);
            let fresh = bake(&baker.world, child);
            baker.bake(child.parent().unwrap(), &|| false);
            let reused = baker.bake(child, &|| false).unwrap();
            let bits = |t: &BakedTile| {
                t.heights
                    .iter()
                    .map(|h| h.map(f32::to_bits))
                    .collect::<Vec<_>>()
            };
            assert_eq!(bits(&fresh), bits(&reused));
            assert!(fresh.albedo == reused.albedo && fresh.min_z == reused.min_z);
        }
    }

    /// One worker descending from the overview. Cache each parent exactly
    /// as the streamer does. Include uninhabited tiles as well as busy sites.
    #[test]
    #[ignore = "release benchmark, requires a compiled pack"]
    fn stream_bake_timing() {
        let world = real_world().expect("run roshar-build first");
        let points = [
            (4110.0, 1740.0),
            (4501.504, 937.984),
            (2739.5, 1536.0),
            (1040.0, 1650.0),
            (3506.0, 1550.0),
            (4800.0, 1250.0),
            (4108.288, 1699.84),
            (2180.0, 910.0),
            (2642.871, 1148.976),
            (2420.736, 1257.472),
            (2559.3, 1118.9),
            (4500.0, 935.0),
        ]
        .map(|(x, y)| DVec2::new(x, y) * 1e3);
        roshar_gen::prepare_world(&world).unwrap();
        // The renderer extracts this once from its ground array at startup.
        crate::textures::ground_grain(texel_m(roshar_gen::TILE_MAX_LOD) as f32);
        let baker = Baker::new(world);
        for p in points {
            baker.bake(node_at(p, 0), &|| false).unwrap();
        }
        for lod in 1..=roshar_gen::TILE_MAX_LOD {
            let mut timings = Vec::new();
            for p in points {
                let t = std::time::Instant::now();
                let tile = baker.bake(node_at(p, lod), &|| false).unwrap();
                timings.push(t.elapsed().as_secs_f64() * 1e3);
                std::hint::black_box(tile);
            }
            println!(
                "LOD {lod:>2} mean {:.2} ms, per site {timings:.2?}",
                timings.iter().sum::<f64>() / timings.len() as f64
            );
        }
    }

    #[test]
    fn bake_timing() {
        let Some(world) = real_world() else { return };
        for lod in 0..=12u8 {
            let t = std::time::Instant::now();
            let mut bytes = 0;
            for s in world.settlements.iter().step_by(2) {
                bytes = bake(&world, node_at(s.pos, lod)).bytes();
            }
            let n = world.settlements.iter().step_by(2).count();
            println!(
                "LOD {lod:>2}: {:.2} ms/tile, {} KB",
                t.elapsed().as_secs_f64() * 1e3 / n as f64,
                bytes / 1024
            );
        }
    }

    #[test]
    fn a_scene_changes_only_tiles_that_are_baked_again() {
        let Some(world) = real_world() else { return };
        roshar_gen::prepare_world(&world).unwrap();
        for (i, scene) in world.scenes.iter().enumerate() {
            let then = world.with_scene(Some(i));
            let area = scene.area();
            let mut different = 0;
            for lod in [6, 9, 11] {
                let changed = |k: usize| {
                    let angle = k as f64 * std::f64::consts::TAU / 36.0;
                    let size = NodeId::new(lod, 0, 0).size_m();
                    // Around the edge of the area, inside and outside.
                    let from = area.radius_m + size * ((k % 3) as f64 - 0.9);
                    let id = node_at(area.center + glam::DVec2::from_angle(angle) * from, lod);
                    let (a, b) = (bake(&world, id), bake(&then, id));
                    let same = a.albedo == b.albedo
                        && a.normal == b.normal
                        && a.ground == b.ground
                        && a.aux == b.aux
                        && a.heights == b.heights;
                    assert!(same || crate::lod::touched(&[area], id), "{id:?}");
                    !same
                };
                different += (0..36).into_par_iter().filter(|&k| changed(k)).count();
                let middle = node_at(area.center, lod);
                different += (bake(&world, middle).ground != bake(&then, middle).ground) as usize;
            }
            println!("{}: {different} tiles differ", scene.event);
        }
    }
}
