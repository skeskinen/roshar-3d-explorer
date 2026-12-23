//! Layer 1 — Geological Generation.
//!
//! Synthesizes continuous, deterministic terrain height, geological ground cover,
//! fractal coastlines & biome boundaries, Nyquist band-limited Shattered Plains
//! chasms, storm-sheltered laits, river valleys, Purelake islets, and procedural
//! field boulders from `WorldPack`.

use glam::{DVec2, Quat, Vec2, Vec3};
use roshar_pack::{
    Biome, Ground, LOD0_COVER_SIDE, Material, REGION_COLS, REGION_ROWS, REGION_SIZE_M, RiverSpline,
    SEA_LEVEL_M, Shape, Solid, WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack, polygon_distance,
};

use crate::base_terrain::{BaseSample, Surface};
use crate::cover::{self, Tone, Zone};
use crate::land::{Land, land, prior};
use crate::noise::{
    fbm2, grad_noise2, grad_noise2_grid, hash2, ridged_fbm2, smoothstep, splitmix64, u64_to_f32,
};

/// Multi-scale fractal domain-warp octaves applied to LOD 0 macro lookups
/// so biome borders and farmland rims break up organically at every LOD.
/// The two noise fields of every octave also break cover into patches; some serve only for that.
const MACRO_WARP_OCTAVES: [(f64, f32, u64, u64); 7] = [
    // (wavelength_m, amp_m, seed_x_xor, seed_y_xor)
    (46_000.0, 0.0, 0xD000_1111, 0xD000_2222),
    (14_000.0, 2_100.0, 0xD001_1111, 0xD001_2222),
    (4_500.0, 920.0, 0xD002_3333, 0xD002_4444),
    (1_400.0, 400.0, 0xD003_5555, 0xD003_6666),
    (420.0, 150.0, 0xD004_7777, 0xD004_8888),
    (110.0, 45.0, 0xD005_9999, 0xD005_AAAA),
    (31.0, 0.0, 0xD006_BBBB, 0xD006_CCCC),
];

/// Weights of those octaves in the patches of the climate, in broad patches of cover, and in fine
/// ones.
const PATCH_WEIGHTS: [[f32; 3]; 7] = [
    [1.10, 0.00, 0.00],
    [1.00, 0.95, 0.00],
    [0.75, 0.95, 0.00],
    [0.55, 0.70, 0.60],
    [0.40, 0.00, 0.90],
    [0.25, 0.00, 0.75],
    [0.15, 0.00, 0.50],
];

/// Hard upper bound on macro domain-warp magnitude (metres) so macro geography stays canonical.
const MACRO_WARP_MAX_M: f64 = 3_800.0;

/// Ground texture finer than the base terrain resolves: wavelength, amplitude (metres), seed.
pub(crate) const MICRO_RELIEF: [(f64, f32, u64); 3] = [
    (6.5, 0.24, 0x2016),
    (2.0, 0.075, 0x2017),
    (0.92, 0.12, 0x2018),
];

/// Ground-truth vertex spacing at `MAX_LOD = 14` (`16 m / 32 = 0.5 m`).
pub const GROUND_TRUTH_CELL_M: f32 = 0.5;

/// Canonical settlement / `SpotOverride` / `MacroLandmark` anchor where macro domain
/// warping is smoothly attenuated to zero so canonical sites never drift into water.
#[derive(Clone, Copy, Debug)]
pub struct WarpAnchor {
    pub pos: DVec2,
    pub inner_r: f64,
    pub outer_r: f64,
}

/// Pre-filter warp-attenuation anchors overlapping `[min_xy, max_xy]` for O(1) tile queries.
pub fn filter_warp_anchors(world: &WorldPack, min_xy: DVec2, max_xy: DVec2) -> Vec<WarpAnchor> {
    let mut out = Vec::new();
    for s in &world.settlements {
        let inner_r = (s.kind.radius_m() as f64 * 1.5).max(3_500.0);
        let outer_r = inner_r + 10_000.0;
        if s.pos.x + outer_r >= min_xy.x
            && s.pos.x - outer_r <= max_xy.x
            && s.pos.y + outer_r >= min_xy.y
            && s.pos.y - outer_r <= max_xy.y
        {
            out.push(WarpAnchor {
                pos: s.pos,
                inner_r,
                outer_r,
            });
        }
    }
    for sp in &world.spots {
        let inner_r = (sp.radius_m as f64 * 1.5).max(3_500.0);
        let outer_r = inner_r + 10_000.0;
        if sp.center.x + outer_r >= min_xy.x
            && sp.center.x - outer_r <= max_xy.x
            && sp.center.y + outer_r >= min_xy.y
            && sp.center.y - outer_r <= max_xy.y
        {
            out.push(WarpAnchor {
                pos: sp.center,
                inner_r,
                outer_r,
            });
        }
    }
    for lm in &world.landmarks {
        let p = DVec2::new(lm.pos.x, lm.pos.y);
        let inner_r = 4_000.0;
        let outer_r = 14_000.0;
        if p.x + outer_r >= min_xy.x
            && p.x - outer_r <= max_xy.x
            && p.y + outer_r >= min_xy.y
            && p.y - outer_r <= max_xy.y
        {
            out.push(WarpAnchor {
                pos: p,
                inner_r,
                outer_r,
            });
        }
    }
    out
}

/// Compute smooth anchor attenuation `[0..1]` from pre-filtered anchors.
#[inline]
fn warp_attenuation_from_anchors(xy: DVec2, anchors: &[WarpAnchor]) -> f32 {
    let mut atten = 1.0f32;
    for a in anchors {
        let d2 = xy.distance_squared(a.pos);
        if d2 < a.outer_r * a.outer_r {
            if d2 <= a.inner_r * a.inner_r {
                return 0.0;
            }
            let d = d2.sqrt() as f32;
            atten *= smoothstep(a.inner_r as f32, a.outer_r as f32, d);
        }
    }
    atten
}

/// Compute smooth anchor attenuation directly against `world` (for standalone point queries).
fn warp_attenuation_world(world: &WorldPack, xy: DVec2) -> f32 {
    let mut atten = 1.0f32;
    for s in &world.settlements {
        let inner_r = (s.kind.radius_m() as f64 * 1.5).max(3_500.0);
        let outer_r = inner_r + 10_000.0;
        let dx = xy.x - s.pos.x;
        let dy = xy.y - s.pos.y;
        if dx.abs() < outer_r && dy.abs() < outer_r {
            let d2 = dx * dx + dy * dy;
            if d2 < outer_r * outer_r {
                if d2 <= inner_r * inner_r {
                    return 0.0;
                }
                atten *= smoothstep(inner_r as f32, outer_r as f32, d2.sqrt() as f32);
            }
        }
    }
    for sp in &world.spots {
        let inner_r = (sp.radius_m as f64 * 1.5).max(3_500.0);
        let outer_r = inner_r + 10_000.0;
        let dx = xy.x - sp.center.x;
        let dy = xy.y - sp.center.y;
        if dx.abs() < outer_r && dy.abs() < outer_r {
            let d2 = dx * dx + dy * dy;
            if d2 < outer_r * outer_r {
                if d2 <= inner_r * inner_r {
                    return 0.0;
                }
                atten *= smoothstep(inner_r as f32, outer_r as f32, d2.sqrt() as f32);
            }
        }
    }
    for lm in &world.landmarks {
        let inner_r = 4_000.0;
        let outer_r = 14_000.0;
        let dx = xy.x - lm.pos.x;
        let dy = xy.y - lm.pos.y;
        if dx.abs() < outer_r && dy.abs() < outer_r {
            let d2 = dx * dx + dy * dy;
            if d2 < outer_r * outer_r {
                if d2 <= inner_r * inner_r {
                    return 0.0;
                }
                atten *= smoothstep(inner_r as f32, outer_r as f32, d2.sqrt() as f32);
            }
        }
    }
    atten
}

/// Nyquist attenuation weight for a height/fracture octave of `wavelength_m`
/// sampled on a grid with vertex spacing `cell_size_m`.
///
/// Strictly `0.0` below `1.25 * cell_size_m` (no aliasing), smoothly `1.0` above `2.4 * cell_size_m`.
#[inline]
pub(crate) fn nyquist_weight(wavelength_m: f32, cell_size_m: f32) -> f32 {
    smoothstep(cell_size_m * 1.25, cell_size_m * 2.4, wavelength_m)
}

/// Nyquist attenuation for macro domain-warp octaves (slightly gentler rolloff so
/// coarse regional tiles LOD 1..3 stay crisp without single-cell speckles).
#[inline]
fn nyquist_weight_warp(wavelength_m: f32, cell_size_m: f32) -> f32 {
    smoothstep(cell_size_m * 1.45, cell_size_m * 3.0, wavelength_m)
}

/// Weight for a signal that decides ground *cover* (not height) at `cell_size_m`.
///
/// Heights interpolate, so `nyquist_weight` may keep features of ~2 cells. A cover threshold
/// flips whole cells, so a feature needs about 5..8 cells before it reads as a shape rather
/// than as per-cell speckle.
#[inline]
fn cover_weight(wavelength_m: f32, cell_size_m: f32) -> f32 {
    smoothstep(cell_size_m * 5.0, cell_size_m * 8.0, wavelength_m)
}

/// Gradient-noise ladder for cover thresholds: octaves halve from `top_m` for `octaves` steps,
/// and each one fades out once `cell_size_m` can no longer resolve it. Coarse tiles keep the broad
/// shapes that finer tiles refine. Normalised by the full ladder, so the spread at ground
/// scale matches one `grad_noise2` octave and unresolved tiles settle on the majority cover.
fn cover_noise(seed: u64, xy: DVec2, top_m: f64, octaves: u32, gain: f32, cell_size_m: f32) -> f32 {
    let (mut sum, mut norm2, mut amp, mut wl) = (0.0f32, 0.0f32, 1.0f32, top_m);
    for i in 0..octaves {
        norm2 += amp * amp;
        let w = cover_weight(wl as f32, cell_size_m);
        if w > 0.001 {
            let s = seed.wrapping_add((i as u64).wrapping_mul(0x517C_C1B7_2722_0A95));
            sum += amp * w * grad_noise2(s, xy * (1.0 / wl));
        }
        amp *= gain;
        wl *= 0.5;
    }
    sum / norm2.sqrt()
}

/// Wind-packed Frostlands snow sheets, shared by the LOD 0 world pack and every detail level
/// so the snow cover keeps its shape while zooming. Higher ground collects more snow.
pub(crate) fn frost_snow_cover(seed: u64, xy: DVec2, height: f32, cell_size_m: f32) -> bool {
    if height <= 65.0 {
        return false;
    }
    frost_drift(seed, xy, cell_size_m) + 0.55 * smoothstep(90.0, 420.0, height) > 0.36
}

fn frost_drift(seed: u64, xy: DVec2, cell_size_m: f32) -> f32 {
    cover_noise(seed ^ 0xF405_7D4F, xy, 180_000.0, 7, 0.62, cell_size_m)
}

/// Where to look up the macro grids, and the noise that breaks cover into patches.
struct Warp {
    xy: DVec2,
    /// Climate, broad and fine patches (see `PATCH_WEIGHTS`), two independent fields each.
    patch: [[f32; 2]; 3],
}

/// Compute multi-scale fractal domain-warped lookup coordinate for LOD 0 macro grids.
fn macro_warped_xy(
    seed: u64,
    xy: DVec2,
    cell_size_m: f32,
    atten: f32,
    grid: Option<GridPoint<'_>>,
) -> Warp {
    let mut patch = [[0.0f32; 2]; 3];
    let (mut wx, mut wy) = (0.0f64, 0.0f64);
    for (k, &(wl, amp, sx, sy)) in MACRO_WARP_OCTAVES.iter().enumerate() {
        let w = nyquist_weight_warp(wl as f32, cell_size_m);
        if w <= 0.001 {
            continue;
        }
        let (nx, ny) = match grid {
            Some(g) => (g.warp(2 * k), g.warp(2 * k + 1)),
            None => {
                let p = xy * (1.0 / wl);
                (grad_noise2(seed ^ sx, p), grad_noise2(seed ^ sy, p))
            }
        };
        for (p, c) in patch.iter_mut().zip(PATCH_WEIGHTS[k]) {
            p[0] += nx * w * c;
            p[1] += ny * w * c;
        }
        let eff = (amp * w * atten) as f64;
        wx += nx as f64 * eff;
        wy += ny as f64 * eff;
    }
    let len2 = wx * wx + wy * wy;
    if len2 > MACRO_WARP_MAX_M * MACRO_WARP_MAX_M {
        let s = MACRO_WARP_MAX_M / len2.sqrt();
        wx *= s;
        wy *= s;
    }
    Warp {
        xy: DVec2::new(
            (xy.x + wx).clamp(0.0, WORLD_WIDTH_M - 1.0),
            (xy.y + wy).clamp(0.0, WORLD_HEIGHT_M - 1.0),
        ),
        patch,
    }
}

/// Unwarped noise octaves of the domain warp and micro relief, precomputed for a lattice of
/// samples (see `grad_noise2_grid`). Octaves that are band-limited away stay unset and unread.
pub struct NoiseGrid {
    n: usize,
    warp: Vec<f32>,
    micro: Vec<f32>,
}

/// One sample of a `NoiseGrid`.
#[derive(Clone, Copy)]
pub struct GridPoint<'a> {
    grid: &'a NoiseGrid,
    i: usize,
}

impl NoiseGrid {
    pub fn new(seed: u64, xs: &[f64], ys: &[f64], cell_size_m: f32) -> Self {
        let n = xs.len() * ys.len();
        let mut warp = vec![0.0; n * 2 * MACRO_WARP_OCTAVES.len()];
        for (o, &(wl, _, sx, sy)) in warp.chunks_exact_mut(2 * n).zip(&MACRO_WARP_OCTAVES) {
            if nyquist_weight_warp(wl as f32, cell_size_m) > 0.001 {
                let (ox, oy) = o.split_at_mut(n);
                grad_noise2_grid(seed ^ sx, xs, ys, 1.0 / wl, ox);
                grad_noise2_grid(seed ^ sy, xs, ys, 1.0 / wl, oy);
            }
        }
        let mut micro = Vec::new();
        if cell_size_m < 6.0 {
            micro.resize(n * MICRO_RELIEF.len(), 0.0);
            for (o, &(wl, _, s_xor)) in micro.chunks_exact_mut(n).zip(&MICRO_RELIEF) {
                if nyquist_weight(wl as f32, cell_size_m) > 0.001 {
                    grad_noise2_grid(seed ^ s_xor, xs, ys, 1.0 / wl, o);
                }
            }
        }
        Self { n, warp, micro }
    }

    pub fn point(&self, i: usize) -> GridPoint<'_> {
        GridPoint { grid: self, i }
    }
}

impl GridPoint<'_> {
    #[inline]
    fn warp(self, k: usize) -> f32 {
        self.grid.warp[k * self.grid.n + self.i]
    }
    #[inline]
    fn micro(self, k: usize) -> f32 {
        self.grid.micro[k * self.grid.n + self.i]
    }
}

/// Smoothly interpolated macro-scale weights sampled from the 4 nearest LOD 0 cover cells
/// after multi-scale fractal domain warping.
#[derive(Clone, Copy, Debug)]
pub struct MacroSample {
    pub macro_h: f32,
    pub biome: Biome,
    pub nation_id: u16,
    pub pop: f32,
    pub storm: f32,
    /// Population of the wider country, without borders.
    pub people: f32,
    pub shin_w: f32,
    pub purelake_w: f32,
    pub ocean_w: f32,
}

/// Output of Layer 1 geological evaluation at a single world coordinate.
#[derive(Clone, Copy, Debug)]
pub struct GeoSample {
    pub height: f32,
    pub ground: Ground,
    pub biome: Biome,
    pub nation_id: u16,
    /// Steepness of the natural ground, m/m, at the sample spacing.
    pub slope: f32,
    /// Distance to the sea or lake shore, positive on land.
    pub shore_m: f32,
    /// `0..1` fraction inside a carved Shattered Plains chasm (1 = chasm floor).
    pub chasm: f32,
    /// `0..1` shelter factor inside an eastern/central amphitheater lait hollow.
    pub lait_shelter: f32,
    /// `0..1` west-facing storm-leeward shelter (0 = wind-blasted eastern hilltop, 1 = deep leeward shelter).
    pub leeward: f32,
    /// `0..1` warm Horneater Peaks volcanic geothermal pool / rim heat halo.
    pub geothermal: f32,
    /// `0..1` proximity to a verified river's alluvial floodplain terrace.
    pub floodplain: f32,
    /// `0..1` hydrological wetness (verified rivers, chasm streams, lait ponds, coastal spray, hot springs).
    pub wetness: f32,
    /// Continuous signed shore distance in metres (`+` inside water, `0.0` exact shoreline, `-` dry land).
    pub shore_sdf_m: f32,
    /// `0..1` true downstream rapids intensity (high ONLY on steep downhill rivers; `0` on calm water).
    pub water_flow: f32,
    /// Weight of `MICRO_RELIEF` contained in `height`.
    pub micro: f32,
    pub is_water: bool,
    /// Look of the natural ground.
    pub tone: Tone,
    /// Climate shares for the canopy, including three-way boundaries.
    pub vegetation: [f32; Biome::COUNT],
    pub macro_sample: MacroSample,
}

/// Bilinearly sample the LOD 0 region cover/biome/pop/storm grids at ground-truth scale
/// (`cell_size_m = 0.5`) with multi-scale fractal domain warping attenuated around
/// canonical settlements and hero spots.
pub fn sample_macro_smooth(world: &WorldPack, xy: DVec2) -> MacroSample {
    let atten = warp_attenuation_world(world, xy);
    sample_macro_smooth_inner(world, xy, GROUND_TRUTH_CELL_M, atten, None).0
}

fn sample_macro_smooth_inner(
    world: &WorldPack,
    xy: DVec2,
    cell_size_m: f32,
    atten: f32,
    grid: Option<GridPoint<'_>>,
) -> (MacroSample, Zone, [[f32; 2]; 3]) {
    let Warp { xy: wxy, patch } = macro_warped_xy(world.seed, xy, cell_size_m, atten, grid);
    let (macro_h, region_nation) = world.sample_macro_height_and_nation(wxy);
    let zone = land(world).climate.at(wxy);
    let (zone, label) = zone.patchy(patch[0]);

    let total_w = (REGION_COLS * LOD0_COVER_SIDE) as f64;
    let total_h = (REGION_ROWS * LOD0_COVER_SIDE) as f64;
    let gx = ((wxy.x / WORLD_WIDTH_M).clamp(0.0, 1.0) * total_w - 0.5).clamp(0.0, total_w - 1.001);
    let gy = ((wxy.y / WORLD_HEIGHT_M).clamp(0.0, 1.0) * total_h - 0.5).clamp(0.0, total_h - 1.001);
    let x0 = gx as u32;
    let y0 = gy as u32;
    let x1 = (x0 + 1).min(REGION_COLS * LOD0_COVER_SIDE - 1);
    let y1 = (y0 + 1).min(REGION_ROWS * LOD0_COVER_SIDE - 1);
    let tx = (gx - x0 as f64) as f32;
    let ty = (gy - y0 as f64) as f32;

    let (mut pop, mut purelake_w, mut ocean_w) = (0.0f32, 0.0f32, 0.0f32);
    for (cx, cy, w) in [
        (x0, y0, (1.0 - tx) * (1.0 - ty)),
        (x1, y0, tx * (1.0 - ty)),
        (x0, y1, (1.0 - tx) * ty),
        (x1, y1, tx * ty),
    ] {
        let region = world.region(cx / LOD0_COVER_SIDE, cy / LOD0_COVER_SIDE);
        let idx = ((cy % LOD0_COVER_SIDE) * LOD0_COVER_SIDE + cx % LOD0_COVER_SIDE) as usize;
        pop += (region.population[idx] as f32 / 255.0) * w;
        match region.biomes[idx] {
            Biome::Purelake => purelake_w += w,
            Biome::Ocean => ocean_w += w,
            _ => {}
        }
    }

    let m = MacroSample {
        macro_h,
        biome: label.biome,
        nation_id: label.nation.unwrap_or(region_nation),
        pop,
        storm: zone.storm,
        people: zone.people,
        shin_w: zone.of(Biome::Shinovar) + zone.of(Biome::NightwatcherValley),
        purelake_w,
        ocean_w,
    };
    (m, zone, patch)
}

/// Filter `world.rivers` to only those whose bounding box is within `pad_m` of `[min, max]`.
pub fn filter_rivers(
    world: &WorldPack,
    min_xy: DVec2,
    max_xy: DVec2,
    pad_m: f64,
) -> Vec<&RiverSpline> {
    world
        .rivers
        .iter()
        .filter(|riv| {
            let mut rmin = DVec2::splat(f64::MAX);
            let mut rmax = DVec2::splat(f64::MIN);
            for &p in &riv.points {
                rmin = rmin.min(p);
                rmax = rmax.max(p);
            }
            rmax.x + pad_m >= min_xy.x
                && rmin.x - pad_m <= max_xy.x
                && rmax.y + pad_m >= min_xy.y
                && rmin.y - pad_m <= max_xy.y
        })
        .collect()
}

/// Evaluate Layer 1 geological height, cover, and microclimate at ground-truth scale (`cell_size_m = 0.5`).
///
/// Used by `sample_height`, building/bridge/flora placement, and `LOD 14` (`0.5 m` spacing).
pub fn geo_sample(world: &WorldPack, xy: DVec2) -> GeoSample {
    let atten = warp_attenuation_world(world, xy);
    geo_sample_inner(world, xy, GROUND_TRUTH_CELL_M, false, atten, None)
}

/// Evaluate Layer 1 geology with pre-filtered `warp_anchors` at ground-truth scale (`cell_size_m = 0.5`).
pub fn geo_sample_fast(world: &WorldPack, xy: DVec2, warp_anchors: &[WarpAnchor]) -> GeoSample {
    let atten = warp_attenuation_from_anchors(xy, warp_anchors);
    geo_sample_inner(world, xy, GROUND_TRUTH_CELL_M, false, atten, None)
}

/// Evaluate Layer 1 geology with continuous Nyquist band-limiting for a tile whose
/// vertex/cell spacing is `cell_size_m` (`node.size_m() / NODE_QUADS`).
///
/// - `cell_size_m`: smoothly attenuates high-frequency height octaves, domain warps,
///   and Shattered Plains chasm lips/depth so coarse tiles (`LOD 1..5`) stay speckle-free,
///   mid tiles (`LOD 6..8`) show smooth broad canyon depressions, and close tiles
///   (`LOD 11..13`) carve crisp 45–56 m sheer cremstone walls + rocky micro-ripples.
/// - `use_macro_cover`: `true` at regional `LOD 1..4` to avoid fine sub-grid `Shale`
///   speckles while preserving continuous fractal coastlines, snowlines, and farmland.
///
/// Point-by-point reference for `for_each_geo_sample`; used by tests and profiling examples.
#[allow(dead_code)]
pub fn geo_sample_at_scale(
    world: &WorldPack,
    xy: DVec2,
    warp_anchors: &[WarpAnchor],
    cell_size_m: f32,
    use_macro_cover: bool,
) -> GeoSample {
    let atten = warp_attenuation_from_anchors(xy, warp_anchors);
    geo_sample_inner(world, xy, cell_size_m, use_macro_cover, atten, None)
}

/// `geo_sample_at_scale` for every sample of the lattice `xs` x `ys` (row-major), bit-identical to
/// the point version but with the unwarped noise octaves evaluated by row.
#[allow(clippy::too_many_arguments)]
pub fn for_each_geo_sample(
    world: &WorldPack,
    xs: &[f64],
    ys: &[f64],
    warp_anchors: &[WarpAnchor],
    cell_size_m: f32,
    use_macro_cover: bool,
    mut f: impl FnMut(DVec2, &GeoSample),
) {
    let grid = NoiseGrid::new(world.seed, xs, ys, cell_size_m);
    for (j, &y) in ys.iter().enumerate() {
        for (i, &x) in xs.iter().enumerate() {
            let xy = DVec2::new(x, y);
            let geo = grid.point(j * xs.len() + i).sample(
                world,
                xy,
                warp_anchors,
                cell_size_m,
                use_macro_cover,
            );
            f(xy, &geo);
        }
    }
}

impl GridPoint<'_> {
    /// Evaluate only the required points of a noise grid, e.g. between
    /// already sampled probes in an adaptively subdivided cell.
    pub(crate) fn sample(
        self,
        world: &WorldPack,
        xy: DVec2,
        anchors: &[WarpAnchor],
        cell_size_m: f32,
        use_macro_cover: bool,
    ) -> GeoSample {
        let atten = warp_attenuation_from_anchors(xy, anchors);
        geo_sample_inner(world, xy, cell_size_m, use_macro_cover, atten, Some(self))
    }
}

#[derive(Clone, Copy)]
struct CalderaEval {
    /// Blend weight `[0..1]` overriding surrounding mountain elevation.
    blend: f32,
    /// Target caldera elevation (flat `pool_z` in center, volcanic rim ridges around edge).
    target_h: f32,
    /// `0..1` warm geothermal heat halo (melts alpine snow & drives warm-mist flora!).
    geothermal: f32,
    /// `0..1` wet mineral shore rim wetness.
    wetness: f32,
    /// Continuous signed distance in metres to the geothermal pool shore (`+` inside, `-` dry).
    pool_sdf_m: f32,
    /// True inside the leveled flat geothermal mineral pool (`Ground::PurelakeWater`).
    is_pool: bool,
    /// `0..1` warm mossy mineral shore bench immediately encircling the pool.
    moss: f32,
    /// Steepness of the crater wall.
    slope: f32,
}

impl Default for CalderaEval {
    fn default() -> Self {
        Self {
            blend: 0.0,
            target_h: 0.0,
            geothermal: 0.0,
            wetness: 0.0,
            pool_sdf_m: -16.0,
            is_pool: false,
            moss: 0.0,
            slope: 0.0,
        }
    }
}

/// Carve the volcanic crater near `xy`, if there is one (see `land::Caldera`): a rim ridge around a
/// level warm mineral pool (`Ground::PurelakeWater`) with dark crags and a snow-free mossy shore.
fn eval_caldera(world: &WorldPack, land: &Land, xy: DVec2, cell_size_m: f32) -> CalderaEval {
    let mut best = CalderaEval::default();
    let Some(c) = land.caldera(xy) else {
        return best;
    };
    let rel = xy - c.center;
    if rel.length_squared() > (c.reach_m() as f64).powi(2) {
        return best;
    }
    let cal_nw = nyquist_weight(c.radius_m * 1.5, cell_size_m);
    if cal_nw <= 0.001 {
        return best;
    }
    let seed = world.seed;
    let (radius, rim_h, pool_z) = (c.radius_m, c.rim_m, c.pool_m);
    let phase = c.center / 1_100.0;

    // Organic volcanic shoreline & crater rim domain warp.
    let w1 = radius * 0.13 * nyquist_weight(120.0, cell_size_m);
    let w2 = 6.0 * nyquist_weight(28.0, cell_size_m);
    let wx = if w1 > 0.001 {
        grad_noise2(seed ^ 0x404E_0011, xy * (1.0 / 120.0)) * w1
            + if w2 > 0.001 {
                grad_noise2(seed ^ 0x404E_0012, xy * (1.0 / 28.0)) * w2
            } else {
                0.0
            }
    } else {
        0.0
    };
    let wy = if w1 > 0.001 {
        grad_noise2(seed ^ 0x404E_0013, xy * (1.0 / 120.0)) * w1
            + if w2 > 0.001 {
                grad_noise2(seed ^ 0x404E_0014, xy * (1.0 / 28.0)) * w2
            } else {
                0.0
            }
    } else {
        0.0
    };

    let dx_w = rel.x as f32 + wx;
    let dy_w = rel.y as f32 + wy;
    let r = dx_w.hypot(dy_w) / radius;
    if r > 1.46 {
        return best;
    }

    // Azimuthal volcanic peak variation (jagged basalt rim crags + a natural viewing saddle on SW side).
    let ang = dy_w.atan2(dx_w);
    let peak_crag = 0.5
        + 0.5
            * grad_noise2(
                seed ^ 0x404E_0020,
                DVec2::new(
                    (ang.cos() * 2.2) as f64 + phase.x * 3.7,
                    (ang.sin() * 2.2) as f64 + phase.y * 3.7,
                ),
            );
    let saddle = 1.0 - 0.34 * smoothstep(0.35, 0.95, -(ang + 2.35).cos());
    let local_rim_h = rim_h * (0.78 + 0.52 * peak_crag) * saddle;

    // Cross-section from pool center (r=0) -> warm shore bench (r=0.42..0.64)
    // -> steep volcanic crater wall (r=0.64..0.95) -> outer alpine slope (r=0.95..1.44).
    let shore_rise = smoothstep(0.42, 0.66, r) * 6.0;
    let wall_rise = smoothstep(0.62, 0.95, r) * local_rim_h;
    let outer_drop = smoothstep(0.96, 1.44, r) * (local_rim_h * 0.42);
    let micro_crag = if r > 0.46 {
        let cw = nyquist_weight(22.0, cell_size_m);
        if cw > 0.001 {
            grad_noise2(seed ^ 0x404E_0030, xy * (1.0 / 22.0))
                * 2.2
                * cw
                * smoothstep(0.46, 0.70, r)
        } else {
            0.0
        }
    } else {
        0.0
    };

    let target_h = pool_z + shore_rise + wall_rise - outer_drop + micro_crag;
    let blend = (1.0 - smoothstep(0.95, 1.44, r)) * cal_nw;

    if blend > 0.0 {
        let is_pool = r < 0.44 && blend > 0.72;
        let rim_wet = (1.0 - smoothstep(0.42, 0.62, r)) * blend;
        let raw_sdf = ((0.44 - r) * radius).clamp(-16.0, 16.0);
        best = CalderaEval {
            blend,
            target_h: if is_pool { pool_z } else { target_h },
            geothermal: (1.0 - smoothstep(0.42, 0.88, r)) * blend,
            wetness: if is_pool {
                1.0
            } else if rim_wet > 0.01 {
                (0.62 + 0.34 * rim_wet).clamp(0.0, 0.96)
            } else {
                0.0
            },
            pool_sdf_m: -16.0 + (raw_sdf + 16.0) * smoothstep(0.55, 0.78, blend),
            is_pool,
            moss: (1.0 - smoothstep(0.54, 0.72, r)) * smoothstep(0.5, 0.7, blend),
            slope: {
                let t = ((r - 0.62) / 0.33).clamp(0.0, 1.0);
                local_rim_h * 6.0 * t * (1.0 - t) / (0.33 * radius) + 6.0 / (0.24 * radius)
            },
        };
    }

    best
}

// ---------------------------------------------------------------------------
// Canonical Hero Geomorphology & Regional Climate/Sculpting Helpers
// ---------------------------------------------------------------------------

const YEDDAW_CENTER: DVec2 = DVec2::new(1_765_376.0, 1_044_480.0);
const KHARBRANTH_CENTER: DVec2 = DVec2::new(3_083_650.0, 839_800.0);
const THAYLEN_CENTER: DVec2 = DVec2::new(3_157_150.0, 472_000.0);
/// Brinks of the terraces of Thaylen City on its axis, and how much higher the ground is behind them.
/// `world/cities/thaylen_city.toml` has the walls and stairs that go with them.
const THAYLEN_TERRACES: [(f32, f32); 5] = [
    (0.0, 14.0),
    (350.0, 16.0),
    (450.0, 16.0),
    (550.0, 16.0),
    (655.0, 20.0),
];

/// How much farther up the hill a place off the axis of Thaylen City counts.
fn thaylen_bow(y: f32) -> f32 {
    y * y * 2.4e-4
}
const RATHALAS_CENTER: DVec2 = DVec2::new(4_138_000.0, 1_272_000.0);
const NIGHTWATCHER_CENTER: DVec2 = DVec2::new(2_347_008.0, 1_105_920.0);
const URITHIRU_CENTER: DVec2 = DVec2::new(2_420_736.0, 1_257_472.0);
const NARAK_CENTER: DVec2 = DVec2::new(4_501_504.0, 937_984.0);
const AKINAH_CENTER: DVec2 = DVec2::new(419_060.0, 1_496_828.0);
const KASITOR_CENTER: DVec2 = DVec2::new(1_272_050.0, 2_383_500.0);
const SHALLOW_CRYPTS_CENTER: DVec2 = DVec2::new(4_388_550.0, 443_600.0);

/// Compute the crest-signed east-vs-west Misted Mountains rain-shadow factor.
///
/// Returns `(west_slope, dx_crest_m)` where:
/// - `dx_crest_m = xy.x - crest_x(xy.y)` (`> 0` east storm-catching face, `< 0` west Shinovar slope)
/// - `west_slope in [0.0..1.0]` (`1.0` west of spine, `0.0` east of spine).
#[inline]
pub(crate) fn misted_west_slope(xy: DVec2) -> (f32, f32) {
    // Canonical Misted Mountains spine matching `map_extract.rs`:
    // P0 (north) -> P1 (central bend) -> P2 (south).
    const P0: DVec2 = DVec2::new(1_134_592.0, 1_978_368.0);
    const P1: DVec2 = DVec2::new(1_363_968.0, 1_699_840.0);
    const P2: DVec2 = DVec2::new(1_413_120.0, 1_306_624.0);

    let crest_x = if xy.y >= P1.y {
        let t = ((xy.y - P1.y) / (P0.y - P1.y)).clamp(0.0, 1.35);
        P1.x + (P0.x - P1.x) * t
    } else {
        let t = ((P1.y - xy.y) / (P1.y - P2.y)).clamp(0.0, 1.35);
        P1.x + (P2.x - P1.x) * t
    };
    let dx_crest_m = (xy.x - crest_x) as f32;
    let west_slope = 1.0 - smoothstep(-28_000.0, 18_000.0, dx_crest_m);
    (west_slope, dx_crest_m)
}

/// Evaluate coordinates relative to the canonical oriented Nightwatcher's Valley ellipse
/// centered at `(2_347_008.0, 1_105_920.0)` with semi-axes `38 km` SW–NE × `26 km` NW–SE,
/// rotated `+35°` to align with the NE breach.
///
/// Returns `(r_norm, du_m, dv_m)` where `r_norm <= 1.0` is inside the macro Valley hollow.
#[inline]
pub(crate) fn nightwatcher_valley_ellipse(xy: DVec2) -> (f32, f32, f32) {
    const COS35: f64 = 0.819_152_044_288_991_8;
    const SIN35: f64 = 0.573_576_436_351_046;
    let dx = xy.x - NIGHTWATCHER_CENTER.x;
    let dy = xy.y - NIGHTWATCHER_CENTER.y;
    let du = dx * COS35 + dy * SIN35;
    let dv = -dx * SIN35 + dy * COS35;
    let r_norm = ((du / 38_000.0).powi(2) + (dv / 26_000.0).powi(2)).sqrt() as f32;
    (r_norm, du as f32, dv as f32)
}

/// Smoothly step an elevation into soft geological strata benches (zero aliasing/sawtooth).
#[inline]
fn smooth_strata_step(h: f32, step_m: f32) -> f32 {
    let u = h / step_m;
    let base = u.floor();
    let frac = u - base;
    (base + smoothstep(0.18, 0.82, frac)) * step_m
}

/// Evaluate living Reshi Sea Tai-na Greatshell Islands (hero **Relu-na** plus 2 companions)
/// BEFORE the open-ocean early return so they rise sheer and beachless out of warm turquoise
/// shoals with segmented carapace ridges, plunging leg buttresses, and a low shell-plate dock lip.
fn eval_taina_greatshell(
    world: &WorldPack,
    xy: DVec2,
    cell_size_m: f32,
    m: &MacroSample,
    zone: &Zone,
    seabed: f32,
) -> Option<GeoSample> {
    if world.nations.len() < 10 {
        return None;
    }
    // Fast Reshi Sea bounding-box cull.
    if xy.x < 2_380_000.0 || xy.x > 3_080_000.0 || xy.y < 2_200_000.0 || xy.y > 2_510_000.0 {
        return None;
    }

    // (center, yaw_rad, semi_a_m, semi_b_m, peak_z_m)
    const TAINAS: [(DVec2, f64, f32, f32, f32); 3] = [
        // Relu-na (Hero Tai-na Greatshell Island — broadened slightly to ground all ledge huts & dock!)
        (
            DVec2::new(2_666_496.0, 2_281_472.0),
            0.314_159,
            252.0,
            150.0,
            76.0,
        ),
        // Western Tai-na (off Kurth)
        (
            DVec2::new(2_420_736.0, 2_240_512.0),
            -0.418_879,
            200.0,
            122.0,
            62.0,
        ),
        // Eastern Tai-na (near Arak / Sumi)
        (
            DVec2::new(3_035_136.0, 2_469_888.0),
            2.443_461,
            215.0,
            126.0,
            68.0,
        ),
    ];

    for &(center, yaw, a, b, peak_z) in &TAINAS {
        let max_r = (a * 2.65) as f64;
        let rel = xy - center;
        if rel.x.abs() > max_r || rel.y.abs() > max_r {
            continue;
        }
        let cy = yaw.cos();
        let sy = yaw.sin();
        let lx = (rel.x * cy + rel.y * sy) as f32;
        let ly = (-rel.x * sy + rel.y * cy) as f32;
        let u = lx / a;
        let v = ly / b;
        let r = u.hypot(v);
        if r > 2.45 {
            continue;
        }

        // Whole at LOD 7 (64 m cells), where the buildings on the island come into view.
        let island_nw = 1.0 - smoothstep(6.0, 8.0, cell_size_m.log2());
        if island_nw <= 0.001 {
            return None;
        }

        let seed = world.seed;
        // Organic shell-edge crack perturbation (band-limited).
        let nw_crag = nyquist_weight(38.0, cell_size_m);
        let crag = if nw_crag > 0.001 {
            grad_noise2(seed ^ 0x7A1A_0011, xy * (1.0 / 38.0)) * 0.045 * nw_crag
        } else {
            0.0
        };
        let rw = (r + crag).max(0.0);

        // Broad warm turquoise shoal apron (`-1.5..-3.5 m` out to r=1.65) so
        // luminous tropical shallows frame the living greatshell before dropping to deep ocean!
        let shoal_blend = (1.0 - smoothstep(1.65, 2.42, r)) * island_nw;
        let shoal_h = -1.4 - 2.2 * smoothstep(1.12, 1.65, r) - 10.0 * smoothstep(1.65, 2.25, r);

        // Clean ~25 m wet dark-rock intertidal skirt (`rw = 0.94..1.14`) sloping gently from
        // `z = +3.5 m -> -0.6 m` across the waterline so steep cliffs NEVER trigger cyan water spikes!
        let skirt_t = smoothstep(1.14, 0.94, rw);
        let skirt_h = shoal_h * (1.0 - skirt_t) + 3.6 * skirt_t;

        // Steep beachless mountainous carapace dome rising cleanly from the +3.6 m intertidal shelf.
        let dome_mask = smoothstep(0.95, 0.62, rw);
        let dome_rise = dome_mask * (peak_z - 3.6) * (0.64 + 0.36 * (1.0 - rw * rw).max(0.0));

        // Transverse segmented shell-plate ridges + dorsal spine keel.
        let plate_nw = nyquist_weight(34.0, cell_size_m);
        let plates = if plate_nw > 0.001 {
            5.0 * (0.5 + 0.5 * (u * 14.0).cos()) * smoothstep(0.88, 0.30, rw) * plate_nw
        } else {
            0.0
        };
        let keel_nw = nyquist_weight(45.0, cell_size_m);
        let keel = if keel_nw > 0.001 {
            6.0 * (1.0 - smoothstep(0.0, 0.28, v.abs())) * smoothstep(0.86, 0.22, rw) * keel_nw
        } else {
            0.0
        };

        // 6 plunging carapace leg buttresses (3 per flank at u = -0.52, 0.0, +0.52),
        // gently graded across waterline so they stay dark rock without vertical cyan spikes.
        let mut leg_h = -40.0f32;
        let mut leg_w = 0.0f32;
        let leg_nw = nyquist_weight(34.0, cell_size_m);
        if leg_nw > 0.001 && r > 0.68 && r < 1.34 {
            for &lu in &[-0.52f32, 0.0, 0.52] {
                let du_l = (u - lu) / 0.16;
                let flank_v = (v.abs() - 0.98) / 0.32;
                let rib = (1.0 - smoothstep(0.0, 1.0, du_l.abs()))
                    * (1.0 - smoothstep(0.0, 1.0, flank_v.abs()))
                    * smoothstep(0.68, 0.84, r)
                    * leg_nw;
                if rib > 0.01 {
                    let slope_z = 12.0 * (1.0 - smoothstep(0.82, 1.24, r)) - 2.2;
                    leg_h = leg_h.max(slope_z);
                    leg_w = leg_w.max(rib);
                }
            }
        }

        // Leeward south-flank low flat shell-plate landing lip (`u in [-0.42..+0.22], v in [-1.18..-0.72]`).
        let dock_u = (1.0 - smoothstep(0.22, 0.36, (u + 0.10).abs())) * island_nw;
        let dock_v = smoothstep(-1.22, -1.06, v) * (1.0 - smoothstep(-0.82, -0.68, v));
        let dock_w = (dock_u * dock_v).clamp(0.0, 1.0);

        let mut shell_h = skirt_h + dome_rise + plates + keel;
        if leg_w > 0.01 {
            shell_h = shell_h.max(leg_h * leg_w + skirt_h * (1.0 - leg_w));
        }
        if dock_w > 0.01 {
            let dock_z = 2.2;
            shell_h += (dock_z - shell_h) * dock_w;
        }

        // Blend outer shoal smoothly into macro ocean bathymetry.
        let base_ocean = seabed.min(-1.0);
        let h = base_ocean * (1.0 - shoal_blend) + shell_h * shoal_blend;
        // Strictly restrict ocean water & positive shore_sdf to `h < 0.05` so water NEVER paints up cliffs!
        let is_water = h < 0.05;
        let shore_sdf_m = if is_water {
            ((0.05 - h) * 3.5).clamp(0.0, 16.0)
        } else {
            (-0.6 - (h - 0.05) * 6.5).clamp(-16.0, -0.6)
        };
        let ground = if is_water {
            Ground::Ocean
        } else if rw > 0.78 || leg_w > 0.25 || dock_w > 0.25 || h < 4.5 {
            // Wet dark-rock intertidal skirt, beachless carapace cliffs, and flat shell-plate dock lip!
            Ground::HighlandRock
        } else {
            // Mossy segmented shell-back supporting dense tropical jungle + shalebark!
            Ground::Cremstone
        };

        let mut m_out = *m;
        m_out.biome = Biome::ReshiArchipelago;
        m_out.ocean_w = if is_water { 0.85 } else { 0.15 };

        return Some(GeoSample {
            height: h,
            ground,
            biome: Biome::ReshiArchipelago,
            nation_id: 20,
            slope: 0.0,
            shore_m: -shore_sdf_m,
            chasm: 0.0,
            lait_shelter: if is_water { 0.0 } else { 0.65 },
            leeward: if is_water { 0.0 } else { 0.60 },
            geothermal: 0.0,
            floodplain: 0.0,
            wetness: if is_water {
                1.0
            } else if h < 4.0 {
                0.90
            } else {
                0.72
            },
            shore_sdf_m,
            water_flow: 0.0,
            micro: 0.0,
            is_water,
            tone: zone.tone(ground),
            vegetation: Biome::ALL.map(|b| (b == Biome::ReshiArchipelago) as u8 as f32),
            macro_sample: m_out,
        });
    }

    None
}

/// The hill west of the warcamps with the palace of the king on its flat top.
const PINNACLE_CENTER: DVec2 = DVec2::new(4_361_330.0, 971_260.0);

fn pinnacle(xy: DVec2, cell_size_m: f32) -> f32 {
    let rel = xy - PINNACLE_CENTER;
    let d = rel.length() as f32;
    if d > 420.0 {
        return 0.0;
    }
    let weight = 1.0 - smoothstep(24.0, 120.0, cell_size_m);
    let around = (rel / rel.length().max(1.0)) * 240.0;
    let r = d * (1.0 + 0.16 * grad_noise2(0x9177, around * (1.0 / 110.0)));
    let slope = 1.0 - smoothstep(82.0, 330.0, r);
    // Benches of harder rock on the way up.
    let steps = smooth_strata_step(slope * 5.0, 1.0) / 5.0;
    let bare = smoothstep(80.0, 120.0, d) * (1.0 - slope);
    let crags = ridged_fbm2(0x9178, rel * (1.0 / 90.0), 3, 2.1, 0.5) * 9.0 * bare * slope * 4.0;
    ((slope * 0.55 + steps * 0.45) * 68.0 + crags) * weight
}

/// The small crater of the dueling arena, open to the west.
const ARENA: (DVec2, f32) = (DVec2::new(4_363_190.0, 970_230.0), 80.0);

/// Height of the rings of broken rock around the warcamps and the dueling arena.
fn crater_rim(world: &WorldPack, xy: DVec2, cell_size_m: f32) -> f32 {
    let weight = 1.0 - smoothstep(14.0, 70.0, cell_size_m);
    if weight <= 0.0 {
        return 0.0;
    }
    if xy.distance_squared(ARENA.0) < 190.0 * 190.0 {
        return weight * rock_ring(xy - ARENA.0, ARENA.1, 13.0, &[std::f32::consts::PI], 77);
    }
    for camp in &world.warcamps {
        let to = xy - camp.center;
        if (to.length() as f32 - camp.radius_m).abs() < 110.0 {
            return weight * rock_ring(to, camp.radius_m, camp.rim_m, &camp.gates, camp.seed);
        }
    }
    0.0
}

/// Steep inside, a slope of rubble outside, cut by gates.
fn rock_ring(from_center: DVec2, radius_m: f32, rim_m: f32, gates: &[f32], seed: u32) -> f32 {
    let to = from_center.as_vec2();
    let d = to.length().max(1.0);
    let around = (to / d).as_dvec2() * radius_m as f64;
    let noise = |salt: u64, wave: f64| {
        grad_noise2(0xC2A7 ^ salt ^ ((seed as u64) << 8), around * (1.0 / wave))
    };
    let across = d - radius_m * (1.0 + 0.035 * noise(1, 230.0)) - 5.0 * noise(2, 46.0);
    // Broken into teeth, with some gaps down to half its height.
    let teeth = 0.80 + 0.26 * noise(3, 74.0) + 0.20 * noise(4, 23.0);
    let gap = 1.0 - 0.55 * smoothstep(0.18, 0.42, noise(5, 150.0));
    let gate = (gates.iter())
        .map(|&g| {
            let dir = Vec2::from_angle(g);
            let ahead = to.dot(dir) > 0.0;
            let aside = if ahead {
                to.dot(dir.perp()).abs()
            } else {
                f32::MAX
            };
            smoothstep(10.0, 30.0, aside)
        })
        .fold(1.0, f32::min);
    let profile = if across < 0.0 {
        smoothstep(-17.0, 0.0, across).powf(1.4)
    } else {
        let t = (across / (rim_m * 2.4)).min(1.0);
        (1.0 - t) * (1.0 - t)
    };
    rim_m * teeth.max(0.2) * gap * gate * profile
}

/// The Tower, a wedge of a plateau on the Shattered Plains that climbs towards its point in the south
/// east, high above its neighbours. The outline runs along the chasms around it, anticlockwise.
const TOWER_CENTER: DVec2 = DVec2::new(4_470_500.0, 953_450.0);
const TOWER_OUTLINE: [Vec2; 17] = [
    Vec2::new(-779.1, 691.4),
    Vec2::new(-717.4, 469.4),
    Vec2::new(-648.3, 198.0),
    Vec2::new(-569.4, -48.7),
    Vec2::new(-421.4, -320.1),
    Vec2::new(-224.0, -443.4),
    Vec2::new(-51.3, -653.1),
    Vec2::new(96.7, -690.1),
    Vec2::new(294.1, -517.4),
    Vec2::new(454.4, -418.7),
    Vec2::new(479.1, -270.7),
    Vec2::new(318.7, -122.7),
    Vec2::new(195.4, 99.3),
    Vec2::new(72.0, 370.7),
    Vec2::new(-14.3, 580.4),
    Vec2::new(-322.7, 617.4),
    Vec2::new(-569.4, 666.8),
];
const TOWER_RISE_M: f32 = 88.0;
/// Where the chasm west of the Tower is narrow enough for a bridge crew: middle and course.
const TOWER_NARROWS: [(Vec2, Vec2); 2] = [
    (Vec2::new(-692.7, 365.8), Vec2::new(0.24, -0.97)),
    (Vec2::new(-603.9, 54.9), Vec2::new(0.30, -0.954)),
];

/// How far the chasm around `xy` is filled up at the narrows of the Tower.
fn tower_narrows(xy: DVec2, cell_size_m: f32) -> f32 {
    let p = (xy - TOWER_CENTER).as_vec2();
    let fine = 1.0 - smoothstep(4.0, 20.0, cell_size_m);
    let filled = |&(middle, course): &(Vec2, Vec2)| {
        let to = p - middle;
        // The rims are not straight.
        let along = to.dot(course);
        let across = to.dot(course.perp()) + (along * 0.11).sin() * 1.6;
        smoothstep(4.6, 7.6, across.abs())
            * (1.0 - smoothstep(34.0, 62.0, along.abs()))
            * (1.0 - smoothstep(90.0, 130.0, across.abs()))
    };
    fine * TOWER_NARROWS.iter().map(filled).fold(0.0, f32::max)
}

/// How much higher than its neighbours the Tower is at `xy`.
fn tower_rise(xy: DVec2, cell_size_m: f32) -> f32 {
    let p = (xy - TOWER_CENTER).as_vec2();
    if p.abs().max_element() > 900.0 {
        return 0.0;
    }
    let edge = 6.0 + cell_size_m;
    let inside = 1.0 - smoothstep(-edge, edge, polygon_distance(&TOWER_OUTLINE, p));
    let along = p.dot(Vec2::new(0.744, -0.668));
    inside * smoothstep(-330.0, 640.0, along) * TOWER_RISE_M
}

/// Evaluate clean 4-plateau chasm separation around Narak (Stormseat) at `(4_501_504, 937_984)`:
/// - **Narak Two** (circular Oathgate plateau at `[-160, 0]`, `r = 122 m`)
/// - **Narak Prime** (half-moon crescent east/south wrapping `[-160, 0]`, `r_in = 172 m`, `r_out = 485 m`, `-105°..+68°`)
/// - **Narak Four** (north plateau at `[-120, +270]`, `r = 115 m`)
/// - **Narak Three** (southwest plateau at `[-340, -210]`, `r = 122 m`)
///
/// Returns `(narak_blend, plateau_mask)` where `narak_blend` is `1.0` inside
/// `r <= 580 m` and fades to `0.0` at `r >= 760 m`.
fn eval_narak_four_plateaus(xy: DVec2, cell_size_m: f32) -> (f32, f32) {
    let rel = xy - NARAK_CENTER;
    let r_center = rel.length() as f32;
    if r_center > 760.0 {
        return (0.0, 1.0);
    }
    let blend = 1.0 - smoothstep(580.0, 760.0, r_center);
    let dx = rel.x as f32;
    let dy = rel.y as f32;

    // 1. Narak Two (Circular Oathgate Plateau)
    let d_two = 122.0 - (dx + 160.0).hypot(dy);
    // 2. Narak Four (North Plateau)
    let d_four = 115.0 - (dx + 120.0).hypot(dy - 270.0);
    // 3. Narak Three (Southwest Plateau)
    let d_three = 122.0 - (dx + 340.0).hypot(dy + 210.0);
    // 4. Narak Prime (Half-Moon Crescent wrapping East & South around Narak Two)
    let px = dx + 160.0;
    let py = dy;
    let pr = px.hypot(py);
    let pang = py.atan2(px);
    let r_mid = 328.5f32;
    let r_half = 156.5f32; // r_in = 172, r_out = 485
    let d_rad = r_half - (pr - r_mid).abs();
    // Arc from -105° (-1.8326 rad) to +68° (+1.1868 rad): center = -0.3229 rad, half = 1.5097 rad.
    let ang_mid = -0.322_9f32;
    let ang_half = 1.509_7f32;
    let da = (pang - ang_mid + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
        - std::f32::consts::PI;
    let d_arc = (ang_half - da.abs()) * pr.max(172.0);
    let d_prime = d_rad.min(d_arc);

    let d_plat = d_two.max(d_four).max(d_three).max(d_prime);
    let lip = 4.5f32.max(cell_size_m * 1.45);
    let plateau_mask = smoothstep(-lip, lip, d_plat);

    (blend, plateau_mask)
}

#[derive(Clone, Copy, Default)]
struct HeroGeoMod {
    active: bool,
    height: f32,
    ground: Option<Ground>,
    wetness: f32,
    shore_sdf_m: f32,
    is_water: bool,
    force_dry: bool,
    lait_shelter_boost: f32,
    /// How far the landform replaces the natural slope and chasms, `0..1`.
    smooths: f32,
}

/// Band-limit weight for hero landforms several kilometres wide. Their footprint is resolved from
/// LOD 2 on, so they build up over LOD 3..=6 in octaves of cell size; keying them to a 140-160 m
/// detail wavelength instead switched the whole landform (up to 448 m) on between LOD 6 and 7.
#[inline]
fn hero_footprint_weight(cell_size_m: f32) -> f32 {
    1.0 - smoothstep(7.0, 11.0, cell_size_m.log2())
}

/// Evaluate canonical hero site geomorphology (Yeddaw Spiral Trenches, Kharbranth Cliff-Bowl,
/// Thaylen City Bay & Stepped Mountain, Rathalas Rift Canyon, The Valley Horseshoe Canyon,
/// Narak's 4 Chasm-Separated Plateaus, Akinah Northern Island, Kasitor NW Bay, and
/// The Shallow Crypts Southern Harbor).
///
/// Strictly O(1) bounding-box culled so non-hero terrain pays zero cost, and Nyquist band-limited
/// to avoid LOD aliasing/sawtooth.
#[allow(clippy::too_many_arguments)]
fn eval_hero_geomorphology(
    world: &WorldPack,
    land: &Land,
    xy: DVec2,
    cell_size_m: f32,
    base_h: f32,
    t: &BaseSample,
) -> HeroGeoMod {
    if world.nations.len() < 10 {
        return HeroGeoMod::default();
    }

    // Rivers keep their channels and banks.
    let half = t.river_width * 0.5;
    let river_guard = smoothstep(half + 10.0, half + 75.0, t.river_m);
    // Local relief around a site: landforms anchored to sea level at the water's edge add it inland.
    let relief = |site: DVec2| base_h - land.level(world, site);

    // 1. YEDDAW SPIRAL TRENCHES at (1_765_376, 1_044_480)
    //    Grand Shardblade-carved subterranean spiral canyon streets (24..28 m wide, -14..-18 m deep),
    //    with flat Farmland / SteppeSoil inter-trench plain tops and a single central palace mound!
    if (xy.x - YEDDAW_CENTER.x).abs() < 1_950.0 && (xy.y - YEDDAW_CENTER.y).abs() < 1_950.0 {
        let rel = xy - YEDDAW_CENTER;
        let r = rel.length() as f32;
        if r < 1_900.0 {
            let plain_blend = (1.0 - smoothstep(1_580.0, 1_900.0, r)) * river_guard;
            let trench_nw = (1.0 - smoothstep(24.0, 72.0, cell_size_m)) * plain_blend;

            // Subtle central Grand Palace mound peeking above the flat Tashikki plain.
            let mound = 7.0 * (1.0 - smoothstep(45.0, 150.0, r)) * plain_blend;

            let theta = (rel.y as f32)
                .atan2(rel.x as f32)
                .rem_euclid(std::f32::consts::TAU);
            let lip = 3.2f32.max(cell_size_m * 1.15);

            // 4-turn Archimedean spiral main canyon (`r = 160..1_320 m`, pitch = 250 m, 26 m wide!).
            let pitch = 250.0f32;
            let spiral_frac = ((r - 160.0) / pitch - theta / std::f32::consts::TAU).rem_euclid(1.0);
            let d_spiral = spiral_frac.min(1.0 - spiral_frac) * pitch;
            let spiral_rad_w =
                smoothstep(155.0, 195.0, r) * (1.0 - smoothstep(1_240.0, 1_340.0, r));
            let hw_main = 13.5f32;
            let main_t = (1.0 - smoothstep((hw_main - lip).max(0.0), hw_main + lip, d_spiral))
                * spiral_rad_w;

            // 12 radial spoke canyon alleys connecting spiral rings (`r = 180..1_300 m`, 16 m wide).
            let spoke_frac = (theta * 12.0 / std::f32::consts::TAU).rem_euclid(1.0);
            let d_spoke = spoke_frac.min(1.0 - spoke_frac) * (r * std::f32::consts::TAU / 12.0);
            let spoke_rad_w = smoothstep(170.0, 205.0, r) * (1.0 - smoothstep(1_220.0, 1_310.0, r));
            let hw_spoke = 8.0f32;
            let spoke_t = (1.0 - smoothstep((hw_spoke - lip).max(0.0), hw_spoke + lip, d_spoke))
                * spoke_rad_w;

            // 4 outward storm-drainage outfall channels (45°, 135°, 225°, 315°; `r = 1_220..1_860 m`).
            let out_frac = ((theta - std::f32::consts::FRAC_PI_4) * 4.0 / std::f32::consts::TAU)
                .rem_euclid(1.0);
            let d_out = out_frac.min(1.0 - out_frac) * (r * std::f32::consts::TAU / 4.0);
            let out_rad_w =
                smoothstep(1_180.0, 1_260.0, r) * (1.0 - smoothstep(1_760.0, 1_880.0, r));
            let hw_out = 10.5f32;
            let out_t =
                (1.0 - smoothstep((hw_out - lip).max(0.0), hw_out + lip, d_out)) * out_rad_w;

            let trench_mask = main_t.max(spoke_t * 0.90).max(out_t) * trench_nw;
            let depth = if main_t >= spoke_t { 16.5 } else { 14.5 };
            let h = base_h + mound - trench_mask * depth;

            let ground = if out_t * trench_nw > 0.65 {
                Some(Ground::ChasmRock)
            } else if trench_mask > 0.66 {
                Some(Ground::Cobble)
            } else if trench_mask > 0.14 {
                Some(Ground::Cremstone)
            } else if r > 165.0 && r < 1_520.0 && plain_blend > 0.5 {
                let near_lip = (d_spiral < hw_main + 5.5 && spiral_rad_w > 0.2)
                    || (d_spoke < hw_spoke + 4.0 && spoke_rad_w > 0.2);
                if near_lip {
                    Some(Ground::SteppeSoil)
                } else {
                    Some(Ground::Farmland)
                }
            } else {
                None
            };

            return HeroGeoMod {
                active: true,
                height: h,
                ground,
                wetness: if out_t * trench_nw > 0.55 {
                    0.82
                } else if trench_mask > 0.55 {
                    0.62
                } else {
                    0.0
                },
                shore_sdf_m: -16.0,
                is_water: false,
                force_dry: r < 1_520.0,
                lait_shelter_boost: trench_mask * 0.6,
                smooths: plain_blend,
            };
        }
    }

    // 2. KHARBRANTH COASTAL CLIFF-BOWL at (3_083_650, 839_800)
    //    Gentle smooth quay shoreline across s = -175..-235 m so all 4 piers attach cleanly to dry
    //    stone quay with zero sawtooth waterline aliasing, framed by towering horseshoe cliffs!
    if (xy.x - KHARBRANTH_CENTER.x).abs() < 2_350.0 && (xy.y - KHARBRANTH_CENTER.y).abs() < 2_350.0
    {
        let rel = xy - KHARBRANTH_CENTER;
        let r = rel.length() as f32;
        if r < 2_300.0 {
            let nw = hero_footprint_weight(cell_size_m);
            let blend = (1.0 - smoothstep(1_550.0, 2_280.0, r)) * nw * river_guard;
            if blend > 0.001 {
                // Opens toward SSW (-120°); +s climbs NNE from harbor up to Conclave!
                let s = (rel.x * 0.5 + rel.y * 0.866_025_4) as f32;
                let t = (rel.x * 0.866_025_4 - rel.y * 0.5) as f32;
                let at = t.abs();

                // Wedge half-width narrows from 420 m at port (s = -132) to 165 m at Conclave (s = +880).
                let u_wedge = ((s + 132.0) / 1_012.0).clamp(0.0, 1.0);
                let wedge_hw = 420.0 - 255.0 * u_wedge;

                // Smooth SSW harbor bay aligned to dry quay bulkhead at s = -132 m (+3.5 m),
                // sloping gently across waterline (z = 0 at s ~ -155 m) to -10.5 m offshore!
                let harbor_s = 1.0 - smoothstep(-215.0, -132.0, s);
                let harbor_t = 1.0 - smoothstep(235.0, 345.0, at);
                let harbor_w = harbor_s * harbor_t;

                // Wedge terraced incline rising from +3.5 m at docks to +156 m at Conclave (6 benches).
                let ramp_smooth = 3.5 + u_wedge * 152.5;
                let bench_u = u_wedge * 6.0;
                let bench_z = 3.5
                    + ((bench_u.floor() + smoothstep(0.18, 0.82, bench_u.fract())) / 6.0) * 152.5;
                let inland = relief(KHARBRANTH_CENTER) * smoothstep(-100.0, 400.0, s);
                let wedge_z = ramp_smooth * 0.55 + bench_z * 0.45 + inland;

                // Steep horseshoe granite cliffs wrapping E, N, and W flanks outside the city wedge.
                let side_cliff = smoothstep(wedge_hw - 35.0, wedge_hw + 360.0, at);
                let back_cliff = smoothstep(840.0, 1_050.0, s);
                let mouth_open = 1.0 - harbor_w;
                let cliff_w = side_cliff.max(back_cliff) * mouth_open;

                let crag_nw = nyquist_weight(120.0, cell_size_m);
                let crag = if crag_nw > 0.001 {
                    (ridged_fbm2(world.seed ^ 0x4B41_B001, xy * (1.0 / 260.0), 3, 2.05, 0.5) - 0.35)
                        * 75.0
                        * crag_nw
                } else {
                    0.0
                };
                let cliff_z = (235.0 + 55.0 * smoothstep(-100.0, 950.0, s) + crag + inland)
                    .max(wedge_z + 25.0);

                let land_z = wedge_z * (1.0 - cliff_w) + cliff_z * cliff_w;
                let bowl_z = land_z * (1.0 - harbor_w) + (-10.5) * harbor_w;

                let h = base_h * (1.0 - blend) + bowl_z * blend;
                let is_water = h <= SEA_LEVEL_M;
                let ground = if is_water {
                    Some(Ground::Ocean)
                } else if cliff_w > 0.42 && blend > 0.45 {
                    Some(Ground::HighlandRock)
                } else {
                    None
                };
                return HeroGeoMod {
                    active: true,
                    height: h,
                    ground,
                    wetness: if is_water { 1.0 } else { 0.0 },
                    shore_sdf_m: ((SEA_LEVEL_M - h) * 3.5).clamp(-16.0, 16.0),
                    is_water,
                    force_dry: false,
                    lait_shelter_boost: (1.0 - cliff_w) * mouth_open * 0.65 * blend,
                    smooths: blend,
                };
            }
        }
    }

    // 3. THAYLEN CITY WESTERN BAY & STEPPED MOUNTAIN at (3_157_150, 472_000)
    //    Gentle smooth harbor shoreline across x = -305..-395 m (waterline at x = -330 m) so all 4
    //    wooden piers (x = -295..-455 m) attach cleanly to dry quay and extend into open bay water!
    if (xy.x - THAYLEN_CENTER.x).abs() < 1_900.0 && (xy.y - THAYLEN_CENTER.y).abs() < 1_900.0 {
        let rel = xy - THAYLEN_CENTER;
        let r = rel.length() as f32;
        if r < 1_850.0 {
            let nw = hero_footprint_weight(cell_size_m);
            let blend = (1.0 - smoothstep(1_250.0, 1_850.0, r)) * nw * river_guard;
            if blend > 0.001 {
                let x = rel.x as f32;
                let y = rel.y as f32;

                // The bay, 11.5 m deep: up to the wall of the quay (+4.5 m) at the docks, with beaches beside it.
                let beach = smoothstep(236.0, 330.0, y.abs());
                let bay_x = 1.0 - smoothstep(-402.0 - 53.0 * beach, -384.0 + 8.0 * beach, x);
                let bay_y = 1.0 - smoothstep(500.0, 680.0, y.abs());
                let bay_w = bay_x * bay_y;

                // Thaylen Field (+4.5), the Low Ward behind the wall, the Ancient Ward, three Loft Wards and
                // the Royal Ward, each on a terrace. They curve around the harbour like seats in a theatre.
                let up = x + thaylen_bow(y);
                let mut city_z = 4.5 + smoothstep(-200.0, -165.0, x) * 4.0;
                // The city narrows towards the top. Past its sides the steps run out into slopes.
                let side = 505.0 - 100.0 * smoothstep(330.0, 660.0, x);
                let past = smoothstep(side - 15.0, side + 50.0, y.abs());
                for (brink, rise) in THAYLEN_TERRACES {
                    let foot = brink - 13.0 - 70.0 * past;
                    city_z += smoothstep(foot, brink + 60.0 * past, up) * rise;
                }
                // Every ward still climbs a little towards the mountain.
                city_z += (up + 165.0).clamp(0.0, 1_050.0) * 0.022;
                // The mountain that shelters it from the storms.
                let ridges = ridged_fbm2(0x7A1F, rel * (1.0 / 420.0), 4, 2.1, 0.5);
                let massif = smoothstep(930.0, 1_560.0, x + thaylen_bow(y).min(140.0));
                city_z += massif * (230.0 + 190.0 * ridges);
                city_z += relief(THAYLEN_CENTER) * smoothstep(900.0, 1_300.0, up);

                // Bluff of the Oathgate.
                let og_w = (1.0 - smoothstep(80.0, 118.0, (x - 720.0).abs()))
                    * (1.0 - smoothstep(66.0, 100.0, (y - 450.0).abs()));
                city_z = city_z * (1.0 - og_w) + 142.0 * og_w;

                // Headlands of bare rock shelter the city and its bay on both sides.
                let arm = smoothstep(side, side + 65.0, y.abs())
                    * smoothstep(-455.0, -400.0, x)
                    * (1.0 - smoothstep(520.0, 700.0, x));
                let crag = grad_noise2(0x7A1E, rel * (1.0 / 70.0)) * 16.0;
                city_z += arm * (34.0 + crag).max(12.0) * (1.0 - og_w);

                // Northern sea drop beyond Oathgate bluff (`y > +610 m`).
                let north_sea = smoothstep(575.0, 675.0, y) * (1.0 - smoothstep(820.0, 1_050.0, x));
                let target_z = (city_z * (1.0 - bay_w) + (-11.5) * bay_w) * (1.0 - north_sea)
                    + (-10.0) * north_sea;

                let h = base_h * (1.0 - blend) + target_z * blend;
                let is_water = h <= SEA_LEVEL_M;
                let ground = if is_water {
                    Some(Ground::Ocean)
                } else if (x > 950.0 || arm > 0.2) && blend > 0.5 {
                    Some(Ground::Shale)
                } else {
                    None
                };
                return HeroGeoMod {
                    active: true,
                    height: h,
                    ground,
                    wetness: if is_water { 1.0 } else { 0.0 },
                    shore_sdf_m: ((SEA_LEVEL_M - h) * 3.5).clamp(-16.0, 16.0),
                    is_water,
                    force_dry: false,
                    lait_shelter_boost: 0.45 * blend,
                    smooths: blend,
                };
            }
        }
    }

    // 4. RATHALAS ("THE RIFT") V-SHAPED CANYON at (4_138_000, 1_272_000)
    //    Raises a flat coastal rock plateau (~96 m) split by a -85 m rugged rock V-shaped canyon
    //    opening cleanly west into the turquoise Sea of Spears bay!
    if (xy.x - RATHALAS_CENTER.x).abs() < 1_650.0 && (xy.y - RATHALAS_CENTER.y).abs() < 980.0 {
        let rel = xy - RATHALAS_CENTER;
        let x = rel.x as f32;
        let y = rel.y as f32;
        if x > -1_600.0 && x < 1_050.0 && y.abs() < 800.0 {
            // Spread over several levels: the drop from rim to bay exceeds 120 m.
            let broad = (1.0 - smoothstep(24.0, 420.0, cell_size_m)) * river_guard;
            let nw = (1.0 - smoothstep(12.0, 140.0, cell_size_m)) * river_guard;
            if broad > 0.001 {
                // Western Sea of Spears bay opening (`x < -640 m, |y| < 480 m`).
                let sea_x = 1.0 - smoothstep(-760.0, -560.0, x);
                let sea_y = 1.0 - smoothstep(340.0, 560.0, y.abs());
                let sea_fade = smoothstep(-1_580.0, -1_220.0, x);
                let sea_w = sea_x * sea_y * sea_fade * broad;

                // Raise a coastal mesa headland (`~96 m`) framing the N/E/S rims of the Rift,
                // tapering cleanly down to the Sea of Spears west of x = -560 m.
                let mesa_x = smoothstep(-740.0, -420.0, x) * (1.0 - smoothstep(680.0, 1_020.0, x));
                let mesa_y = 1.0 - smoothstep(420.0, 760.0, y.abs());
                let mesa_w = mesa_x * mesa_y * broad;
                let rim_h = base_h.max(2.0 * mesa_w) + 58.0 * mesa_w;

                // Rim half-width tapers from 195 m at western Sea of Spears mouth (x = -760)
                // to 118 m at city center (x = 0) down to 26 m at eastern apex (x = +600).
                let east_t = ((x + 760.0) / 1_360.0).clamp(0.0, 1.0);
                let rim_hw = (195.0 - 165.0 * east_t).max(24.0);
                let end_fade = smoothstep(-960.0, -680.0, x) * (1.0 - smoothstep(540.0, 680.0, x));
                let v_raw = (1.0 - (y.abs() / rim_hw).clamp(0.0, 1.0)) * end_fade;

                if v_raw > 0.001 || mesa_w > 0.001 || sea_w > 0.001 {
                    // Subtle terraced V-wall ledges so cantilevered cliff dwellings read crisply.
                    let v_smooth = v_raw.powf(1.22);
                    let v_ledge = smooth_strata_step(v_smooth * 4.0, 1.0) / 4.0;
                    let v_prof = v_smooth * 0.72 + v_ledge * 0.28;

                    let target_depth = (85.0 * (1.0 - 0.18 * smoothstep(250.0, 620.0, x))) * nw;
                    let max_safe = (rim_h - (SEA_LEVEL_M + 2.0)).max(0.0);
                    let cut = (v_prof * target_depth).min(max_safe);
                    let mut h = rim_h - cut;
                    if sea_w > 0.001 {
                        h = h * (1.0 - sea_w) + (-7.5) * sea_w;
                    }

                    let is_sea_bay = h <= SEA_LEVEL_M;
                    let wall_n = grad_noise2(world.seed ^ 0x4A74_0011, xy * (1.0 / 32.0));
                    let ground = if is_sea_bay {
                        Some(Ground::Ocean)
                    } else if v_raw > 0.74 && nw > 0.35 {
                        Some(Ground::ChasmRock)
                    } else if v_raw > 0.10 && nw > 0.35 {
                        // Rugged fractured rock canyon walls (HighlandRock / Cremstone / Shale — NEVER Cobble!).
                        if wall_n > 0.22 {
                            Some(Ground::HighlandRock)
                        } else if wall_n < -0.22 {
                            Some(Ground::Shale)
                        } else {
                            Some(Ground::Cremstone)
                        }
                    } else {
                        None
                    };
                    return HeroGeoMod {
                        active: true,
                        height: h,
                        ground,
                        wetness: if is_sea_bay {
                            1.0
                        } else if v_raw > 0.65 {
                            0.74
                        } else {
                            0.0
                        },
                        shore_sdf_m: if is_sea_bay {
                            ((SEA_LEVEL_M - h) * 3.5).clamp(-16.0, 16.0)
                        } else {
                            -16.0
                        },
                        is_water: is_sea_bay,
                        force_dry: false,
                        lait_shelter_boost: v_raw * 0.80,
                        smooths: mesa_w.max(v_raw).max(sea_w),
                    };
                }
            }
        }
    }

    // 5. THE VALLEY (NIGHTWATCHER'S FOREST) NE-OPENING HORSESHOE CANYON at (2_347_008, 1_105_920)
    //    Wide organic FBM-warped mountain amphitheater (54 km cull, 6-10 km smooth foothill transition,
    //    ZERO straight/L-shaped cliff seams!) opening cleanly NE toward the Pilgrims' Edge Camp!
    if (xy.x - NIGHTWATCHER_CENTER.x).abs() < 54_000.0
        && (xy.y - NIGHTWATCHER_CENTER.y).abs() < 54_000.0
    {
        let dx = (xy.x - NIGHTWATCHER_CENTER.x) as f32;
        let dy = (xy.y - NIGHTWATCHER_CENTER.y) as f32;
        // Organic multi-scale domain warp so mountain walls meander like natural ridges (no polygonal seam!).
        let w1 = nyquist_weight(3_200.0, cell_size_m);
        let w2 = nyquist_weight(1_100.0, cell_size_m);
        let warp_x = if w1 > 0.001 {
            fbm2(world.seed ^ 0x4916_A001, xy * (1.0 / 7_500.0), 3, 2.0, 0.5) * 3_400.0 * w1
                + if w2 > 0.001 {
                    grad_noise2(world.seed ^ 0x4916_A002, xy * (1.0 / 2_400.0)) * 950.0 * w2
                } else {
                    0.0
                }
        } else {
            0.0
        };
        let warp_y = if w1 > 0.001 {
            fbm2(world.seed ^ 0x4916_A003, xy * (1.0 / 7_500.0), 3, 2.0, 0.5) * 3_400.0 * w1
                + if w2 > 0.001 {
                    grad_noise2(world.seed ^ 0x4916_A004, xy * (1.0 / 2_400.0)) * 950.0 * w2
                } else {
                    0.0
                }
        } else {
            0.0
        };

        // Align axis along +48° (opening directly NE toward Pilgrims' Edge Camp at 2_376_000, 1_130_000).
        const COS48: f32 = 0.669_130_6;
        const SIN48: f32 = 0.743_144_8;
        let wdx = dx + warp_x;
        let wdy = dy + warp_y;
        let du = wdx * COS48 + wdy * SIN48;
        let dv = -wdx * SIN48 + wdy * COS48;
        let r_ring = (du / 22_000.0).hypot(dv / 16_000.0);

        if r_ring < 1.56 {
            let nw = nyquist_weight(600.0, cell_size_m) * river_guard;
            if nw > 0.001 {
                let ang = dv.atan2(du); // 0 rad = directly NE toward Pilgrims' Edge Camp!
                let breach_open = 1.0 - smoothstep(0.18, 0.58, ang.abs());
                // Wide 6-10 km organic slope transition from lush valley floor -> mossy foothills -> mountain rim!
                let wall_ring = smoothstep(0.55, 1.02, r_ring)
                    * (1.0 - smoothstep(1.08, 1.54, r_ring))
                    * (1.0 - breach_open);
                let floor_mask = (1.0 - smoothstep(0.45, 0.92, r_ring)) * (1.0 - wall_ring * 0.7);

                // Organic mossy foothold ground cover: lush ShinGrass up lower slopes, HighlandRock only on upper crags!
                let rock_n = grad_noise2(world.seed ^ 0x4916_C001, xy * (1.0 / 480.0));
                let ground = if t.slope + rock_n * 0.10 > rock_slope(cell_size_m) * 1.15 {
                    Some(Ground::HighlandRock)
                } else if floor_mask > 0.20 || wall_ring > 0.15 {
                    Some(Ground::ShinGrass)
                } else {
                    None
                };

                return HeroGeoMod {
                    active: true,
                    height: base_h,
                    ground,
                    wetness: 0.78 * smoothstep(0.10, 0.45, floor_mask),
                    shore_sdf_m: -16.0,
                    is_water: false,
                    force_dry: false,
                    lait_shelter_boost: floor_mask * 0.90,
                    smooths: 0.0,
                };
            }
        }
    }

    // The craters of the warcamps.
    let rim = crater_rim(world, xy, cell_size_m) + pinnacle(xy, cell_size_m);
    if rim > 0.01 {
        return HeroGeoMod {
            active: true,
            height: base_h + rim,
            ground: (rim > 3.0).then_some(Ground::Cremstone),
            wetness: 0.0,
            shore_sdf_m: -16.0,
            is_water: false,
            force_dry: false,
            lait_shelter_boost: 0.0,
            smooths: 0.0,
        };
    }

    // 6. NARAK (STORMSEAT) FOUR CHASM-SEPARATED PLATEAUS at (4_501_504, 937_984)
    //    Replaces the natural chasms around the city with the gaps between its four plateaus.
    if (xy.x - NARAK_CENTER.x).abs() < 780.0 && (xy.y - NARAK_CENTER.y).abs() < 780.0 {
        let (narak_blend, plateau_mask) = eval_narak_four_plateaus(xy, cell_size_m);
        if narak_blend > 0.001 {
            let chasm_nw = (1.0 - smoothstep(28.0, 120.0, cell_size_m)) * narak_blend;
            let gap_frac = (1.0 - plateau_mask) * chasm_nw;
            let plateau = land.fill_chasms(xy, cell_size_m, base_h);
            let h = base_h + (plateau - gap_frac * 54.0 - base_h) * narak_blend;

            let cover_nw = 1.0 - smoothstep(32.0, 96.0, cell_size_m);
            let ground = if gap_frac * cover_nw > 0.36 {
                Some(Ground::ChasmRock)
            } else if plateau_mask > 0.52 && narak_blend > 0.45 {
                Some(Ground::Cremstone)
            } else {
                None
            };
            return HeroGeoMod {
                active: true,
                height: h,
                ground,
                wetness: if gap_frac > 0.55 { 0.72 } else { 0.0 },
                shore_sdf_m: -16.0,
                is_water: false,
                force_dry: true,
                lait_shelter_boost: 0.0,
                smooths: narak_blend,
            };
        }
    }

    // 6b. THE TOWER, raised between the chasms that are there anyway.
    let (rise, filled) = (tower_rise(xy, cell_size_m), tower_narrows(xy, cell_size_m));
    if rise > 0.01 || filled > 0.001 {
        let depth = land.fill_chasms(xy, cell_size_m, base_h) - base_h;
        return HeroGeoMod {
            active: true,
            height: base_h
                + depth * filled
                + rise * (1.0 - smoothstep(0.0, 26.0, depth * (1.0 - filled))),
            ground: None,
            wetness: 0.0,
            shore_sdf_m: -16.0,
            is_water: false,
            force_dry: false,
            lait_shelter_boost: 0.0,
            smooths: filled,
        };
    }

    // 7. AKINAH ("THE ROCK OF SECRETS") NORTHERN ISLAND at (419_060, 1_496_828)
    //    Isolated bleached stone island (r <= 620 m covering 10-petaled rosette, sandy beach out
    //    to ~820 m holding greatshell carapaces) surrounded by open ocean (-3.5..-12.5 m) where
    //    the 40-ft Soulcast spearhead spike ring (r = 1_380 m) stands in open water!
    if (xy.x - AKINAH_CENTER.x).abs() < 2_850.0 && (xy.y - AKINAH_CENTER.y).abs() < 2_850.0 {
        let rel = xy - AKINAH_CENTER;
        let r = rel.length() as f32;
        if r < 2_800.0 {
            let nw = hero_footprint_weight(cell_size_m) * river_guard;
            let blend = (1.0 - smoothstep(2_150.0, 2_780.0, r)) * nw;
            if blend > 0.001 {
                let shore_n = grad_noise2(world.seed ^ 0xA11A_5404, xy * (1.0 / 320.0)) * 48.0;
                let ang = (rel.y as f32).atan2(rel.x as f32);
                // Southern navigable harbor approach channel through azimuth -108°..-72° (-1.885..-1.257 rad).
                let south_da = (ang + std::f32::consts::FRAC_PI_2 + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                let south_chan = 1.0 - smoothstep(0.18, 0.42, south_da.abs());

                let r_eff = (r + shore_n - south_chan * 110.0).max(0.0);
                // Low flat bleached stone rosette platform (+8.5 m out to r = 560 m),
                // sloping gently across beach (r = 560..820 m) down into open ocean (-3.5..-12.5 m)
                // across the entire 1_380 m spearhead spike ring!
                let land_drop = smoothstep(540.0, 860.0, r_eff);
                let deep_drop = smoothstep(860.0, 1_550.0, r_eff);
                let island_z = 8.5 * (1.0 - land_drop)
                    + (-3.5) * land_drop * (1.0 - deep_drop)
                    + (-12.5) * deep_drop
                    - south_chan * smoothstep(520.0, 760.0, r) * 5.0;

                let h = base_h * (1.0 - blend) + island_z * blend;
                let is_water = h <= SEA_LEVEL_M;
                let ground = if is_water {
                    Some(Ground::Ocean)
                } else if h < 3.6 {
                    Some(Ground::Sand)
                } else if r < 560.0 {
                    Some(Ground::Cremstone)
                } else {
                    Some(Ground::Shale)
                };
                return HeroGeoMod {
                    active: true,
                    height: h,
                    ground,
                    wetness: if is_water {
                        1.0
                    } else if h < 3.0 {
                        0.62
                    } else {
                        0.0
                    },
                    shore_sdf_m: ((SEA_LEVEL_M - h) * 3.5).clamp(-16.0, 16.0),
                    is_water,
                    force_dry: false,
                    lait_shelter_boost: 0.0,
                    smooths: blend,
                };
            }
        }
    }

    // 8. KASITOR NW HARBOR BAY & CUSICESH PEDESTAL CHANNEL at (1_272_050, 2_383_500)
    //    Carves a clean NW-opening bay along nw_dist = (-x + y) * 0.7071 so all 4 golden Cusicesh
    //    pedestals (nw_dist = 509..615 m) and both wooden quays (281..397 m) stand in open ocean
    //    while the golden 4-story Iriali city stays cleanly dry SE of nw_dist <= 285 m!
    if (xy.x - KASITOR_CENTER.x).abs() < 1_950.0 && (xy.y - KASITOR_CENTER.y).abs() < 1_950.0 {
        let rel = xy - KASITOR_CENTER;
        let r = rel.length() as f32;
        if r < 1_900.0 {
            let nw = hero_footprint_weight(cell_size_m) * river_guard;
            let blend = (1.0 - smoothstep(1_320.0, 1_880.0, r)) * nw;
            if blend > 0.001 {
                const INV_SQRT2: f32 = std::f32::consts::FRAC_1_SQRT_2;
                let nw_dist = (-rel.x as f32 + rel.y as f32) * INV_SQRT2;
                let sw_ne = (rel.x as f32 + rel.y as f32) * INV_SQRT2;

                // Wide open NW bay aligned to dry quay bulkhead at nw_dist = 243 m (+5.5 m),
                // sloping smoothly across waterline (z = 0 at nw_dist ~ 274 m) to -14 m offshore!
                let bay_nw = smoothstep(243.0, 345.0, nw_dist);
                let bay_lat = 1.0 - smoothstep(780.0, 1_080.0, sw_ne.abs());
                let bay_w = bay_nw * bay_lat;

                // Terraced dry golden Iriali waterfront rising SE from +5.5 m at quay to +28 m upper city.
                let dry_z = 5.5
                    + smoothstep(243.0, -320.0, nw_dist) * 22.0
                    + (base_h - 27.5).max(0.0) * smoothstep(100.0, -1_100.0, nw_dist);
                let bay_depth = -7.5 - 6.5 * smoothstep(345.0, 680.0, nw_dist);
                let target_z = dry_z * (1.0 - bay_w) + bay_depth * bay_w;

                let h = base_h * (1.0 - blend) + target_z * blend;
                let is_water = h <= SEA_LEVEL_M;
                let ground = if is_water {
                    Some(Ground::Ocean)
                } else if nw_dist > 250.0 && h < 4.5 {
                    Some(Ground::Sand)
                } else {
                    None
                };
                return HeroGeoMod {
                    active: true,
                    height: h,
                    ground,
                    wetness: if is_water { 1.0 } else { 0.0 },
                    shore_sdf_m: ((SEA_LEVEL_M - h) * 3.5).clamp(-16.0, 16.0),
                    is_water,
                    force_dry: false,
                    lait_shelter_boost: 0.0,
                    smooths: blend,
                };
            }
        }
    }

    // 9. THE SHALLOW CRYPTS SOUTHERN FROSTLANDS HARBOR at (4_388_550, 443_600)
    //    Clean southern ocean bay (local.y < -85 m -> -6..-16 m), dry fortified town shelf
    //    (local.y >= -65 m -> >= +7..14 m, ZERO turquoise puddles under cobble!), rising northward
    //    into wind-drifted snowy dark-granite Frostlands hills!
    if (xy.x - SHALLOW_CRYPTS_CENTER.x).abs() < 2_050.0
        && (xy.y - SHALLOW_CRYPTS_CENTER.y).abs() < 2_050.0
    {
        let rel = xy - SHALLOW_CRYPTS_CENTER;
        let r = rel.length() as f32;
        if r < 2_000.0 {
            let nw = hero_footprint_weight(cell_size_m) * river_guard;
            let blend = (1.0 - smoothstep(1_380.0, 1_980.0, r)) * nw;
            if blend > 0.001 {
                let x = rel.x as f32;
                let y = rel.y as f32;

                // Smooth southern bay aligned to dry quay bulkhead at y = -68 m (+8.5 m),
                // sloping cleanly into -6.5..-16 m open ocean south of y = -95 m!
                let headland_guard = smoothstep(125.0, 210.0, x) * smoothstep(-105.0, -45.0, y);
                let bay_y = (1.0 - smoothstep(-145.0, -68.0, y)) * (1.0 - headland_guard * 0.85);
                let bay_x = 1.0 - smoothstep(820.0, 1_220.0, x.abs());
                let bay_w = bay_y * bay_x;

                // Dry town plateau (+8..13 m) climbing into rugged snowy Frostlands granite bluffs north of y = +140 m!
                let crag_n = ridged_fbm2(world.seed ^ 0x5C47_0011, xy * (1.0 / 320.0), 3, 2.0, 0.5);
                let town_z = 8.5
                    + smoothstep(-60.0, 150.0, y) * 6.5
                    + smoothstep(135.0, 480.0, y) * (42.0 + 36.0 * crag_n)
                    + smoothstep(260.0, 620.0, x.abs())
                        * (28.0 + 24.0 * crag_n)
                        * smoothstep(-60.0, 80.0, y)
                    + relief(SHALLOW_CRYPTS_CENTER) * smoothstep(0.0, 400.0, y);
                let bay_depth = -6.5 - 9.5 * smoothstep(-120.0, -360.0, y);
                let target_z = town_z * (1.0 - bay_w) + bay_depth * bay_w;

                let h = base_h * (1.0 - blend) + target_z * blend;
                let is_water = h <= SEA_LEVEL_M;
                let drift_n = fbm2(world.seed ^ 0x5C47_5A00, xy * (1.0 / 260.0), 2, 2.0, 0.5);
                let ground = if is_water {
                    Some(Ground::Ocean)
                } else if (y > 165.0 || x.abs() > 310.0) && h > 18.0 {
                    // Drape surrounding Frostlands hills smoothly in wind-drifted Snow & dark granite!
                    if drift_n > -0.10 || h > 42.0 {
                        Some(Ground::Snow)
                    } else {
                        Some(Ground::HighlandRock)
                    }
                } else if y > -75.0 && y <= 165.0 {
                    Some(Ground::HighlandRock)
                } else {
                    None
                };
                return HeroGeoMod {
                    active: true,
                    height: h,
                    ground,
                    wetness: if is_water { 1.0 } else { 0.0 },
                    shore_sdf_m: ((SEA_LEVEL_M - h) * 3.5).clamp(-16.0, 16.0),
                    is_water,
                    force_dry: false,
                    lait_shelter_boost: 0.0,
                    smooths: blend,
                };
            }
        }
    }

    HeroGeoMod::default()
}

/// Bare rock shows through above this slope (m/m). Coarse tiles see smoothed slopes.
fn rock_slope(cell_size_m: f32) -> f32 {
    0.52 - 0.24 * smoothstep(4.0, 10.0, cell_size_m.max(1.0).log2())
}

/// Whether an authored landform may put land in the sea or open the coast around `xy`.
fn near_coastal_hero(world: &WorldPack, xy: DVec2) -> bool {
    world.nations.len() >= 10
        && [
            KHARBRANTH_CENTER,
            THAYLEN_CENTER,
            RATHALAS_CENTER,
            AKINAH_CENTER,
            KASITOR_CENTER,
            SHALLOW_CRYPTS_CENTER,
        ]
        .iter()
        .any(|c| (xy - *c).abs().max_element() < 2_900.0)
}

fn geo_sample_inner(
    world: &WorldPack,
    xy: DVec2,
    cell_size_m: f32,
    use_macro_cover: bool,
    warp_atten: f32,
    grid: Option<GridPoint<'_>>,
) -> GeoSample {
    let (mut m, zone, [_, broad, fine]) =
        sample_macro_smooth_inner(world, xy, cell_size_m, warp_atten, grid);
    let seed = world.seed;
    let land = land(world);
    let ls = land.sample(xy, cell_size_m).unwrap_or_else(|| prior(&m));
    let t = ls.terrain;

    // The macro grids follow the shore only to 8 km; the land surface decides.
    if land.base().is_some() {
        let inland = (ls.shore_m / 8_000.0).clamp(-0.5, 0.5);
        (m.ocean_w, m.purelake_w) = match ls.water {
            Surface::Purelake => (0.0, 0.5 - inland),
            Surface::Lake => (0.0, 0.0),
            _ => (0.5 - inland, 0.0),
        };
    }

    // Living Tai-na greatshells rise out of the open sea.
    if let Some(taina) = eval_taina_greatshell(world, xy, cell_size_m, &m, &zone, t.height) {
        return taina;
    }

    if ls.shore_m <= 0.0 && ls.water == Surface::Purelake {
        return purelake_sample(seed, xy, cell_size_m, -ls.shore_m, m, &zone);
    }
    let lake = ls.water == Surface::Lake;
    if ls.shore_m <= 0.0 && (lake || !near_coastal_hero(world, xy)) {
        // The mesh of fresh water is its surface, that of the sea is the sea floor.
        let (height, ground) = if lake {
            (t.water, Ground::PurelakeWater)
        } else {
            (t.height.min(-0.05), Ground::Ocean)
        };
        return GeoSample {
            height,
            ground,
            biome: if lake { m.biome } else { Biome::Ocean },
            nation_id: m.nation_id,
            slope: 0.0,
            shore_m: ls.shore_m,
            chasm: 0.0,
            lait_shelter: 0.0,
            leeward: 0.0,
            geothermal: 0.0,
            floodplain: 0.0,
            wetness: 1.0,
            shore_sdf_m: (-ls.shore_m).min(16.0),
            water_flow: 0.0,
            micro: 0.0,
            is_water: true,
            tone: zone.tone(ground),
            vegetation: Biome::ALL.map(|b| (b == Biome::Ocean) as u8 as f32),
            macro_sample: m,
        };
    }

    // The sheltered western slopes of the Misted Mountains belong to Shinovar's climate.
    // The west-facing Misted vegetation has its own altitude response. Its
    // grassy soil blends into Shinovar without moving the label or trees.
    let vegetation = zone.vegetation();
    let mut zone = zone;
    let misted = zone.weight[Biome::MistedMountains as usize];
    let misted_west = if misted > 0.0 {
        misted_west_slope(xy).0
    } else {
        0.0
    };
    if misted_west > 0.0 {
        zone.weight[Biome::MistedMountains as usize] -= misted * misted_west;
        zone.weight[Biome::Shinovar as usize] += misted * misted_west;
    }
    let mut height = t.height;
    let mut slope = t.slope;

    // Ripples and pebbles below the finest octave of the base terrain.
    let river_edge = t.river_m - t.river_width * 0.5;
    let rough = smoothstep(2.0, 30.0, river_edge) * smoothstep(0.0, 40.0, ls.shore_m);
    if rough > 0.0 && cell_size_m < 6.0 {
        for (k, &(wl, amp, s_xor)) in MICRO_RELIEF.iter().enumerate() {
            let nw = nyquist_weight(wl as f32, cell_size_m);
            if nw > 0.001 {
                let n = grid.map_or_else(
                    || grad_noise2(seed ^ s_xor, xy * (1.0 / wl)),
                    |g| g.micro(k),
                );
                height += n * amp * nw * rough;
            }
        }
    }

    let mut micro = rough;

    // Volcanic craters: level warm pools inside basalt rims.
    let caldera = eval_caldera(world, land, xy, cell_size_m);
    if caldera.blend > 0.001 {
        height += (caldera.target_h - height) * caldera.blend;
        micro *= 1.0 - caldera.blend;
        slope += (caldera.slope - slope) * caldera.blend;
    }

    // Rivers: inside the channel the terrain mesh is the water surface.
    let mut wetness = (t.chasm * 0.60).max(caldera.wetness);
    let mut river_sdf_m = -16.0f32;
    let mut water_flow = 0.0f32;
    let mut floodplain = 0.0f32;
    let mut is_river_water = false;
    if t.river_m < f32::INFINITY && caldera.blend < 0.5 {
        let half = t.river_width * 0.5;
        let resolved = 1.0 - smoothstep(half * 1.15, half * 2.4, cell_size_m);
        let plain = half + (t.river_width * 1.2).clamp(60.0, 320.0);
        floodplain = (1.0 - smoothstep(half * 1.15, plain, t.river_m))
            * smoothstep(half + 2.0, half + 14.0, t.river_m)
            * (1.0 - smoothstep(0.03, 0.12, slope));
        if resolved > 0.005 {
            river_sdf_m = -16.0 + ((half - t.river_m).clamp(-16.0, 16.0) + 16.0) * resolved;
            if river_sdf_m > -14.0 {
                wetness = wetness.max(0.55 + 0.40 * smoothstep(-14.0, -0.2, river_sdf_m));
            }
            water_flow = smoothstep(0.012, 0.055, t.river_fall)
                * smoothstep(-2.5, 0.8, river_sdf_m)
                * resolved;
            if river_sdf_m > 0.0 && resolved > 0.45 {
                is_river_water = true;
                wetness = 1.0;
                height = t.river_level;
            } else {
                // Keep the immediate bank above water. A lower hollow farther
                // out must stay low: extending this clamp to the river index
                // boundary cuts a vertical step hundreds of metres inland.
                let bank = 1.0 - smoothstep(8.0, 40.0, river_edge);
                height += (t.river_level + 0.25 - height).max(0.0) * bank * resolved;
            }
        }
    }

    let hero = eval_hero_geomorphology(world, land, xy, cell_size_m, height, &t);
    let mut lait_shelter = (t.lait * 1.25).clamp(0.0, 1.0);
    if hero.active {
        if hero.height != height {
            micro = 0.0;
        }
        height = hero.height;
        wetness = wetness.max(hero.wetness);
        lait_shelter = (lait_shelter + hero.lait_shelter_boost).clamp(0.0, 1.0);
        slope *= 1.0 - hero.smooths;
    }

    // Stream-washed western slopes of the Misted Mountains.
    let wash =
        smoothstep(0.05, 0.85, misted * misted_west) * (1.0 - smoothstep(1_350.0, 1_650.0, height));
    if wash > 0.0 {
        let n = grad_noise2(seed ^ 0x2013, xy * (1.0 / 280.0));
        wetness = wetness.max(wash * (0.32 + 0.30 * smoothstep(0.25, 0.72, -n)));
    }
    // Storm-driven spray along the shore.
    if m.ocean_w > 0.0 && height < 14.0 {
        let spray = (1.0 - smoothstep(0.5, 13.0, height))
            * (1.0 - smoothstep(40.0, 260.0, ls.shore_m))
            * (0.45 + 0.45 * m.storm);
        wetness = wetness.max(spray * smoothstep(0.0, 0.45, m.ocean_w));
    }

    // Signed shore distance across all water, positive inside.
    let mut shore_sdf_m = if hero.active && hero.shore_sdf_m > -16.0 {
        hero.shore_sdf_m
    } else {
        -ls.shore_m
    }
    .max(river_sdf_m)
    .max(caldera.pool_sdf_m)
    .clamp(-16.0, 16.0);
    if hero.active && hero.force_dry {
        shore_sdf_m = -16.0;
    }

    let slope_lee = smoothstep(-0.10, 0.80, t.lee) * smoothstep(0.02, 0.10, slope);
    let exposed = t.storm * (1.0 - slope_lee);
    let leeward = ((slope_lee * 0.70 + lait_shelter * 0.95 + t.chasm * 0.35)
        * (1.0 - exposed * 0.45))
        .clamp(0.0, 1.0);

    let is_fresh_water = !hero.force_dry
        && (is_river_water
            || caldera.is_pool
            || (hero.is_water && hero.ground == Some(Ground::PurelakeWater)));
    let is_water = is_fresh_water || height <= SEA_LEVEL_M;

    // Urithiru's warmth keeps its surroundings free of snow, through a ragged melt ring.
    let d_uri = xy.distance(URITHIRU_CENTER) as f32;
    let mut thaw = 0.0;
    if world.nations.len() >= 10 && !is_water && d_uri < 2_600.0 {
        thaw = 1.0 - smoothstep(850.0, 1_850.0, d_uri + 330.0 * fine[0]);
        wetness = wetness.max(0.68 * (1.0 - (thaw - 0.5).abs() * 1.9).clamp(0.0, 1.0));
    }

    let (ground, tone) = if is_water {
        let g = if is_fresh_water {
            Ground::PurelakeWater
        } else {
            Ground::Ocean
        };
        let mut tone = zone.tone(g);
        // Mineral pools are emerald; other mountain lakes are not.
        tone.horneater = if caldera.is_pool {
            1.0
        } else {
            tone.horneater.min(0.4)
        };
        (g, tone)
    } else if let Some(g) = hero.ground {
        (g, zone.tone(g))
    } else {
        cover::natural(
            &zone,
            &cover::Site {
                height,
                steep: slope / rock_slope(cell_size_m),
                slope,
                storm: t.storm,
                lee: leeward,
                lait: lait_shelter,
                river_m: river_edge.max(0.0),
                shore_m: ls.shore_m,
                sea: m.ocean_w > 0.0,
                farmed: if use_macro_cover && m.pop > 0.70 {
                    smoothstep(0.75, 0.87, m.pop + 0.04 * broad[0])
                        * (1.0 - smoothstep(700.0, 1_000.0, height))
                        * (1.0 - smoothstep(0.03, 0.08, slope))
                        * zone.arable()
                } else {
                    0.0
                },
                chasm: t.chasm
                    * (1.0 - hero.smooths)
                    * (1.0 - smoothstep(128.0, 420.0, cell_size_m)),
                crater: smoothstep(0.05, 0.6, caldera.blend),
                geothermal: caldera.geothermal,
                moss: caldera.moss,
                thaw,
                y: xy.y,
                broad,
                fine,
                drift: if zone.of(Biome::Frostlands) > 0.0 {
                    frost_drift(seed, xy, cell_size_m)
                } else {
                    0.0
                },
            },
        )
    };

    GeoSample {
        height,
        ground,
        biome: m.biome,
        nation_id: m.nation_id,
        slope,
        shore_m: ls.shore_m,
        chasm: t.chasm * (1.0 - hero.smooths),
        lait_shelter,
        leeward,
        geothermal: caldera.geothermal,
        floodplain,
        wetness: wetness.clamp(0.0, 1.0),
        shore_sdf_m,
        water_flow: if is_water { water_flow } else { 0.0 },
        micro: if is_water { 0.0 } else { micro },
        is_water,
        tone,
        vegetation,
        macro_sample: m,
    }
}

/// Placid shallows over a flat stone bed, with low stone islets clustered near the shore.
/// `offshore_m` is the distance to the lake's edge.
fn purelake_sample(
    seed: u64,
    xy: DVec2,
    cell_size_m: f32,
    offshore_m: f32,
    m: MacroSample,
    zone: &Zone,
) -> GeoSample {
    let octave = |s: u64, wl: f32| {
        let w = nyquist_weight(wl, cell_size_m);
        if w > 0.001 {
            grad_noise2(seed ^ s, xy * (1.0 / wl as f64)) * w
        } else {
            0.0
        }
    };
    let islet_w = nyquist_weight(340.0, cell_size_m);
    let islet_n = if islet_w > 0.001 {
        fbm2(seed ^ 0x55AA_1122, xy * (1.0 / 340.0), 3, 2.1, 0.5) * islet_w
    } else {
        0.0
    };
    let near_shore = 1.0 - smoothstep(300.0, 3_600.0, offshore_m);
    let lo = 0.44 + (1.0 - near_shore) * 0.26;
    let islet_h = smoothstep(lo, lo + 0.16, islet_n)
        * smoothstep(20.0, 160.0, offshore_m)
        * (1.35 + 1.30 * near_shore + 0.35 * octave(0x55AA_3344, 48.0)).max(0.0);
    let is_islet = islet_h > 0.42;
    // As with the rivers and lakes, this mesh is the water surface. The
    // stone bed is drawn by the water shader beneath the reflections.
    let ground = match islet_h {
        h if h <= 0.42 => Ground::PurelakeWater,
        h if h < 0.78 => Ground::Sand,
        _ => Ground::Cremstone,
    };
    GeoSample {
        height: crate::hydrology::PURELAKE_WATER_Z + (islet_h - 0.42).max(0.0),
        ground,
        biome: Biome::Purelake,
        nation_id: m.nation_id,
        slope: 0.0,
        shore_m: -offshore_m,
        chasm: 0.0,
        lait_shelter: 0.25,
        leeward: 0.35,
        geothermal: 0.0,
        floodplain: 0.0,
        wetness: if is_islet { 0.65 } else { 1.0 },
        shore_sdf_m: ((0.42 - islet_h) * 14.0).min(offshore_m).clamp(-16.0, 16.0),
        water_flow: 0.0,
        micro: 0.0,
        is_water: !is_islet,
        tone: zone.tone(ground),
        vegetation: Biome::ALL.map(|b| (b == Biome::Purelake) as u8 as f32),
        macro_sample: m,
    }
}

/// Square world area for which objects are emitted, and the finest `min_lod` of interest.
#[derive(Clone, Copy, Debug)]
pub struct EmitArea {
    pub origin: DVec2,
    pub size: f64,
    pub lod: u8,
}

impl EmitArea {
    pub fn origin_m(self) -> DVec2 {
        self.origin
    }
    pub fn size_m(self) -> f64 {
        self.size
    }
    pub fn contains(self, p: DVec2) -> bool {
        let max = self.origin + DVec2::splat(self.size);
        p.x >= self.origin.x && p.x < max.x && p.y >= self.origin.y && p.y < max.y
    }
}

/// Which part of the boulder placement to scatter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoulderKind {
    /// 1.6-3.8 m boulders and crem rim spikes.
    Coarse,
    /// 0.65-1.65 m field stones.
    Fine,
    /// Offshore rock stacks up to 38 m.
    SeaStack,
}

/// Scatter procedural geological field boulders (`Shape::Rock`) on rocky slopes
/// skipping water, chasm cliffs, and cleared human sites. Each kind has its own fixed world lattice.
///
/// `surface_query(xy)` returns `(GeoSample, final_height, cleared)` evaluated once per candidate.
pub fn scatter_boulders<F>(
    world: &WorldPack,
    node: EmitArea,
    kind: BoulderKind,
    mut surface_query: F,
    out_solids: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> (GeoSample, f32, bool),
{
    let origin = node.origin_m();
    let size = node.size_m();
    let max_xy = origin + DVec2::splat(size);

    // Coarse boulders on `36 m` cells, smaller field stones on `18 m` cells. Sea stacks are the
    // water candidates of the coarse lattice.
    let (cell_m, min_lod, r_min, r_max, base_prob) = match kind {
        BoulderKind::Coarse | BoulderKind::SeaStack => (36.0, 9u8, 1.6f32, 3.8f32, 0.28f32),
        BoulderKind::Fine => (18.0, 11, 0.65, 1.65, 0.24),
    };
    let stacks = kind == BoulderKind::SeaStack;
    // Highest roll that can place anything of this kind.
    let max_roll = if stacks { 0.095 } else { base_prob * 1.75 };

    {
        let ix0 = (origin.x / cell_m).floor() as i64;
        let iy0 = (origin.y / cell_m).floor() as i64;
        let ix1 = (max_xy.x / cell_m).floor() as i64;
        let iy1 = (max_xy.y / cell_m).floor() as i64;
        let tier_seed = world.seed ^ (min_lod as u64).wrapping_mul(0xBEEF_CAFE_1234_5678);

        for iy in iy0..=iy1 {
            for ix in ix0..=ix1 {
                let h = hash2(tier_seed, ix, iy);
                let p_roll = u64_to_f32(h);
                if p_roll > max_roll {
                    continue;
                }
                let h2 = splitmix64(h);
                let h3 = splitmix64(h2);
                let wx = (ix as f64 + 0.12 + 0.76 * u64_to_f32(h2) as f64) * cell_m;
                let wy = (iy as f64 + 0.12 + 0.76 * u64_to_f32(h3) as f64) * cell_m;
                if wx < origin.x || wx >= max_xy.x || wy < origin.y || wy >= max_xy.y {
                    continue;
                }
                let xy = DVec2::new(wx, wy);
                let (geo, z, cleared) = surface_query(xy);
                if geo.is_water != stacks || cleared || (geo.chasm > 0.18 && geo.chasm < 0.75) {
                    continue;
                }

                // Special offshore / lake sea-stack formations (coarse LOD >= 9 tier only!):
                // 1) Sea of Spears rock spires west of Rathalas (`x in 3_990..4_137.5 km, y in 1_150..1_282 km`)
                // 2) Dramatic dark granite sea-stacks offshore of The Shallow Crypts (`local.y < -200 m`)
                // 3) Frostlands wet granite coastal sea-stacks (`ocean_w > 0.10, height in -4.5..0 m`)
                if geo.is_water {
                    if min_lod == 9 && world.nations.len() >= 10 {
                        let in_sea_of_spears = (3_990_000.0..=4_137_500.0).contains(&wx)
                            && (1_150_000.0..=1_282_000.0).contains(&wy);
                        let sc_dx = wx - SHALLOW_CRYPTS_CENTER.x;
                        let sc_dy = wy - SHALLOW_CRYPTS_CENTER.y;
                        let in_shallow_crypts_bay =
                            sc_dx.abs() < 780.0 && (-1_100.0..=-200.0).contains(&sc_dy);
                        let in_frost_coast = geo.biome == Biome::Frostlands
                            && geo.height > -4.5
                            && geo.macro_sample.ocean_w > 0.10;
                        if in_sea_of_spears && p_roll < 0.055 {
                            let h4 = splitmix64(h3);
                            let h5 = splitmix64(h4);
                            let sx = 7.0 + 11.0 * u64_to_f32(h4);
                            let sy = 5.5 + 9.0 * u64_to_f32(h5);
                            let sz = 16.0 + 22.0 * u64_to_f32(splitmix64(h5));
                            out_solids.push(Solid {
                                pos: Vec3::new(
                                    (wx - origin.x) as f32,
                                    (wy - origin.y) as f32,
                                    z + sz * 0.42,
                                ),
                                rot: Quat::from_rotation_z(
                                    u64_to_f32(splitmix64(h4 ^ 0x5EA5)) * std::f32::consts::TAU,
                                ),
                                half: Vec3::new(sx, sy, sz),
                                shape: Shape::Rock,
                                material: Material::DarkAshlar,
                                tint: [0.46, 0.48, 0.52],
                                min_lod: 9,
                            });
                        } else if in_shallow_crypts_bay && p_roll < 0.095 {
                            let h4 = splitmix64(h3);
                            let h5 = splitmix64(h4);
                            let sx = 6.5 + 8.5 * u64_to_f32(h4);
                            let sy = 5.5 + 7.5 * u64_to_f32(h5);
                            let sz = 14.0 + 18.0 * u64_to_f32(splitmix64(h5));
                            out_solids.push(Solid {
                                pos: Vec3::new(
                                    (wx - origin.x) as f32,
                                    (wy - origin.y) as f32,
                                    SEA_LEVEL_M + sz * 0.42,
                                ),
                                rot: Quat::from_rotation_z(
                                    u64_to_f32(splitmix64(h4 ^ 0x5C47)) * std::f32::consts::TAU,
                                ),
                                half: Vec3::new(sx, sy, sz),
                                shape: Shape::Rock,
                                material: Material::DarkAshlar,
                                tint: [0.40, 0.44, 0.50],
                                min_lod: 9,
                            });
                        } else if in_frost_coast && p_roll < 0.08 {
                            let h4 = splitmix64(h3);
                            let h5 = splitmix64(h4);
                            let sx = 4.5 + 6.5 * u64_to_f32(h4);
                            let sy = 4.0 + 5.5 * u64_to_f32(h5);
                            let sz = 6.5 + 10.0 * u64_to_f32(splitmix64(h5));
                            out_solids.push(Solid {
                                pos: Vec3::new(
                                    (wx - origin.x) as f32,
                                    (wy - origin.y) as f32,
                                    z + sz * 0.45,
                                ),
                                rot: Quat::from_rotation_z(
                                    u64_to_f32(splitmix64(h4 ^ 0xF405)) * std::f32::consts::TAU,
                                ),
                                half: Vec3::new(sx, sy, sz),
                                shape: Shape::Rock,
                                material: Material::DarkAshlar,
                                tint: [0.52, 0.56, 0.62],
                                min_lod: 9,
                            });
                        }
                    }
                    continue;
                }

                // Unclaimed Hills (`Biome::StormBarrens`): westward-leaning crem-buildup rim spikes
                // crowning the eastern cliff lip of amphitheater laits (`unclaimed_hills_lait_flora.jpg`)!
                if min_lod == 9
                    && geo.biome == Biome::StormBarrens
                    && geo.ground == Ground::HighlandRock
                    && geo.lait_shelter > 0.02
                    && geo.lait_shelter < 0.78
                    && p_roll < 0.42
                {
                    let h4 = splitmix64(h3);
                    let h5 = splitmix64(h4);
                    let len = 3.8 + 2.4 * u64_to_f32(h4);
                    let wid = 1.1 + 0.85 * u64_to_f32(h5);
                    let ht = 1.8 + 1.4 * u64_to_f32(splitmix64(h5));
                    // Pitch -28° around Y so crem buildup spikes jut dramatically WESTWARD (`-X`)!
                    let yaw = (u64_to_f32(splitmix64(h4 ^ 0xC4E3)) - 0.5) * 0.32;
                    let rot = Quat::from_rotation_z(yaw) * Quat::from_rotation_y(-0.488_7);
                    out_solids.push(Solid {
                        pos: Vec3::new(
                            (wx - origin.x) as f32,
                            (wy - origin.y) as f32,
                            z + ht * 0.42,
                        ),
                        rot,
                        half: Vec3::new(len, wid, ht),
                        shape: Shape::StormWedge,
                        material: Material::CremStone,
                        tint: [0.80, 0.76, 0.68],
                        min_lod: 9,
                    });
                    continue;
                }

                // Biome boulder density multiplier (elevated on wet chasm floors, Herdaz hills & creek banks!).
                let is_chasm_debris = geo.biome == Biome::ShatteredPlains && geo.chasm >= 0.72;
                let is_herdaz = geo.nation_id == 13 && geo.biome == Biome::StormCoast;
                let is_horneater_crag = geo.biome == Biome::HorneaterPeaks
                    && geo.ground == Ground::VolcanicRock
                    && geo.geothermal > 0.04;
                let biome_mult = if is_chasm_debris {
                    1.65
                } else if is_herdaz {
                    1.45
                } else {
                    match geo.biome {
                        Biome::Shinovar => 0.18,
                        Biome::NightwatcherValley => 0.36,
                        Biome::Purelake => 0.25,
                        Biome::MakabakSteppe => 0.45,
                        Biome::MistedMountains
                        | Biome::TowerMountains
                        | Biome::HorneaterPeaks
                        | Biome::StormBarrens
                        | Biome::Frostlands => 1.35,
                        _ => 0.85 + geo.floodplain * 0.35,
                    }
                };
                if p_roll > base_prob * biome_mult {
                    continue;
                }

                let h4 = splitmix64(h3);
                let h5 = splitmix64(h4);
                let rx = r_min + (r_max - r_min) * u64_to_f32(h4);
                // Westward-swept chasm floodwater debris boulders elongate slightly along E-W wash;
                // Horneater volcanic caldera walls sport dramatic tall angular obsidian/basalt crags!
                let (ry, rz, yaw) = if is_chasm_debris {
                    let ry = rx * (0.52 + 0.34 * u64_to_f32(h5));
                    let rz = rx * (0.38 + 0.32 * u64_to_f32(splitmix64(h5)));
                    let yaw = (u64_to_f32(splitmix64(h4 ^ 0x5555)) - 0.5) * 0.65;
                    (ry, rz, yaw)
                } else if is_horneater_crag {
                    let ry = rx * (0.62 + 0.45 * u64_to_f32(h5));
                    let rz = rx * (0.95 + 0.65 * u64_to_f32(splitmix64(h5)));
                    let yaw = u64_to_f32(splitmix64(h4 ^ 0x5555)) * std::f32::consts::TAU;
                    (ry, rz, yaw)
                } else {
                    let ry = rx * (0.68 + 0.52 * u64_to_f32(h5));
                    let rz = rx * (0.45 + 0.42 * u64_to_f32(splitmix64(h5)));
                    let yaw = u64_to_f32(splitmix64(h4 ^ 0x5555)) * std::f32::consts::TAU;
                    (ry, rz, yaw)
                };

                let (material, tint) = if is_herdaz {
                    if (h4 & 1) == 0 {
                        (Material::DarkAshlar, [0.54, 0.56, 0.58])
                    } else {
                        (Material::FieldStone, [0.82, 0.80, 0.76])
                    }
                } else {
                    match geo.biome {
                        Biome::HorneaterPeaks => {
                            if is_horneater_crag {
                                (Material::DarkAshlar, [0.24, 0.25, 0.29])
                            } else {
                                (Material::DarkAshlar, [0.46, 0.45, 0.47])
                            }
                        }
                        Biome::NightwatcherValley => (Material::FieldStone, [0.40, 0.56, 0.38]),
                        Biome::ShatteredPlains => {
                            if geo.chasm > 0.5 {
                                (Material::DarkAshlar, [0.56, 0.60, 0.58])
                            } else {
                                (Material::CremStone, [0.92, 0.88, 0.82])
                            }
                        }
                        Biome::MakabakSteppe => (Material::FieldStone, [1.05, 0.92, 0.78]),
                        Biome::Frostlands => (Material::DarkAshlar, [0.60, 0.64, 0.70]),
                        _ => (Material::FieldStone, [0.88, 0.86, 0.82]),
                    }
                };

                out_solids.push(Solid {
                    pos: Vec3::new(
                        (wx - origin.x) as f32,
                        (wy - origin.y) as f32,
                        z + rz * 0.45,
                    ),
                    rot: Quat::from_rotation_z(yaw),
                    half: Vec3::new(rx, ry, rz),
                    shape: Shape::Rock,
                    material,
                    tint,
                    min_lod,
                });
            }
        }
    }
}

/// Find a scenic Horneater Peaks volcanic geothermal caldera pool surrounded by dark
/// basalt crater walls and snow-dusted alpine peaks, returning `(pool_center_xy, pool_water_z, crater_radius)`.
pub fn find_horneater_pool_vista(world: &WorldPack) -> (DVec2, f32, f32) {
    let mut best_score = f32::NEG_INFINITY;
    let mut best_res: Option<(DVec2, f32, f32)> = None;
    for c in land(world).calderas() {
        let center = c.center;
        let g = geo_sample(world, center);
        if g.ground != Ground::PurelakeWater || g.geothermal < 0.75 {
            continue;
        }

        // Sample rim heights, volcanic basalt ridges, & snow-dusted peaks around the caldera perimeter!
        let mut max_rim_z = g.height;
        let mut snow_hits = 0u32;
        let mut volc_hits = 0u32;
        let mut pool_hits = 0u32;
        for ring_i in 0..8 {
            let ang = ring_i as f64 * (std::f64::consts::TAU / 8.0);
            let dir = DVec2::new(ang.cos(), ang.sin());
            // Check broad pool size.
            let gp = geo_sample(world, center + dir * (c.radius_m * 0.28) as f64);
            if gp.ground == Ground::PurelakeWater {
                pool_hits += 1;
            }
            // Check dark volcanic crater walls & the snow-dusted ground beyond.
            for dist in [c.radius_m * 0.85, c.radius_m * 1.45] {
                let gr = geo_sample(world, center + dir * dist as f64);
                max_rim_z = max_rim_z.max(gr.height);
                if gr.ground == Ground::Snow {
                    snow_hits += 1;
                } else if gr.ground == Ground::VolcanicRock {
                    volc_hits += 1;
                }
            }
        }

        let relief = max_rim_z - g.height;
        // Favor wide pools (pool_hits == 8), dramatic crater rim relief (80..220 m),
        // rich dark volcanic basalt caldera ridges (volc_hits >= 4) crowned by snow-dusted
        // outer alpine peaks (snow_hits >= 3, not buried 100% under white snow!).
        let snow_balance = if (2..=10).contains(&snow_hits) {
            (snow_hits.min(7) as f32) * 16.0
        } else if snow_hits > 10 {
            60.0
        } else {
            0.0
        };
        let alt_bonus = 1.0 - ((g.height - 2080.0).abs() / 650.0).min(1.0);
        let score = pool_hits as f32 * 18.0
            + relief.min(220.0) * 0.65
            + (volc_hits.min(10) as f32) * 18.0
            + snow_balance
            + alt_bonus * 40.0
            // Wide shores have villages.
            + if c.has_village() { 90.0 } else { 0.0 };

        if score > best_score {
            best_score = score;
            best_res = Some((center, g.height, c.radius_m));
        }
    }

    best_res.unwrap_or_else(|| {
        let anchor = DVec2::new(3_601_792.0, 1_534_400.0);
        (anchor, geo_sample(world, anchor).height, 300.0)
    })
}

/// Helper to make sure we don't accidentally drop unused imports warnings.
#[allow(dead_code)]
fn _region_size_check() -> f64 {
    REGION_SIZE_M
}

#[cfg(test)]
mod tests {
    use super::*;
    use roshar_pack::{Biome, Ground};

    #[test]
    fn confluences_keep_continuous_banks_and_water() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        let (junction, _) = crate::find_river_confluence_vista(&world).unwrap();
        // A narrower tributary once cut across the main channel and
        // switched its signed bank distance from -16 to +16 in a metre.
        for y in (-400..=400).step_by(40) {
            let mut last = None;
            for x in -400..=400 {
                let p = junction + DVec2::new(x as f64, y as f64);
                let d = geo_sample(&world, p).shore_sdf_m;
                if let Some(prev) = last {
                    assert!(f32::abs(d - prev) < 3.0, "bank step at {p}: {prev} to {d}");
                }
                last = Some(d);
            }
        }
        // At this join the two projected levels differ by four metres.
        let p = DVec2::new(4_226_104.2, 1_892_615.8);
        let a = geo_sample(&world, p - DVec2::X);
        let b = geo_sample(&world, p);
        assert!(a.is_water && b.is_water);
        assert!((a.height - b.height).abs() < 0.5);
    }

    #[test]
    fn narrow_inlets_keep_the_traced_shore() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        // Fjords of Herdaz and the long inlet behind New Natanan, 3 to 8 km wide. Switching from
        // the traced shore to distances of the coarse grid once made a 14 m cliff on dry land.
        let places = [
            DVec2::new(4_370_000.0, 2_177_000.0),
            DVec2::new(4_506_000.0, 2_086_000.0),
            DVec2::new(4_664_000.0, 2_087_000.0),
            DVec2::new(4_843_000.0, 1_919_000.0),
            DVec2::new(4_990_000.0, 1_463_000.0),
        ];
        for at in places {
            let mut wet = 0;
            for across in [DVec2::X, DVec2::Y] {
                let mut last: Option<GeoSample> = None;
                for k in -1_000..=1_000 {
                    let p = at + across * k as f64 * 10.0;
                    let s = geo_sample(&world, p);
                    wet += s.is_water as i32;
                    if let Some(l) = last {
                        let (shore, rise) = (s.shore_m - l.shore_m, s.height - l.height);
                        assert!(shore.abs() < 120.0, "shore jumps {shore} m at {p}");
                        let dry = !s.is_water && !l.is_water;
                        assert!(!dry || rise.abs() < 5.0, "{rise} m cliff at {p}");
                    }
                    last = Some(s);
                }
            }
            assert!(wet > 200, "no inlet at {at}");
        }
    }

    #[test]
    fn storm_erosion_fades_onto_sheltered_slopes() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        // SE of the Shinovar Oathgate. The 3% contour used to have a
        // near-vertical 11 m step where the first storm grooves switched on.
        let p = DVec2::new(1_062_999.9, 1_621_335.6);
        let a = geo_sample(&world, p - DVec2::X * 0.25);
        let b = geo_sample(&world, p + DVec2::X * 0.25);
        assert!((a.height - b.height).abs() < 0.5);
        let report = crate::terrain_lint::lint_terrain(&world, Some((p, 1_500.0)));
        assert!(report.drops.is_empty(), "{:?}", report.drops);
    }

    #[test]
    fn valley_floors_do_not_end_in_vertical_steps() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        // Southeast of Urithiru. The old water-level clamp ended in a
        // 70 m step here, more than 490 m from the actual bank.
        let p = DVec2::new(2_642_871.0, 1_148_976.1);
        let mut last = None;
        for i in -160..=160 {
            let xy = p + DVec2::Y * (0.25 * i as f64);
            let z = crate::sample_height(&world, xy);
            if let Some(prev) = last {
                assert!(f32::abs(z - prev) < 1.0, "step at {xy}: {prev} to {z}");
            }
            last = Some(z);
        }
        let report = crate::terrain_lint::lint_terrain(&world, Some((p, 1_500.0)));
        assert!(report.drops.is_empty(), "{:?}", report.drops);
    }

    #[test]
    fn hero_geomorphology_and_climate_invariants_hold() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../world/build/roshar.world"
        );
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let world = roshar_pack::codec::decode_world(&bytes).unwrap();

        // 1. Misted Mountains crest-signed rain-shadow symmetry check.
        let (west_w, dx_w) = misted_west_slope(DVec2::new(1_300_000.0, 1_699_840.0));
        let (east_w, dx_e) = misted_west_slope(DVec2::new(1_430_000.0, 1_699_840.0));
        assert!(
            dx_w < 0.0 && west_w > 0.9,
            "west of Misted crest should have west_slope > 0.9, got {west_w}"
        );
        assert!(
            dx_e > 0.0 && east_w < 0.1,
            "east of Misted crest should have west_slope < 0.1, got {east_w}"
        );

        // 2. Relu-na (Reshi Tai-na Greatshell Island) rises sheer & beachless above warm turquoise shallows!
        let relu_peak = geo_sample(&world, DVec2::new(2_666_496.0, 2_281_472.0));
        assert_eq!(relu_peak.biome, Biome::ReshiArchipelago);
        assert!(
            relu_peak.height > 60.0,
            "Relu-na carapace peak must exceed 60 m, got {}",
            relu_peak.height
        );
        assert_ne!(
            relu_peak.ground,
            Ground::Sand,
            "Relu-na must be beachless (never Sand)"
        );
        let relu_shoal = geo_sample(&world, DVec2::new(2_666_496.0 + 310.0, 2_281_472.0));
        assert!(
            relu_shoal.is_water && relu_shoal.height > -5.5 && relu_shoal.height < 0.0,
            "Relu-na outer apron should be shallow turquoise water, got z={}",
            relu_shoal.height
        );

        // 3. Kharbranth Coastal Cliff-Bowl: SSW harbor water -> rising city wedge -> towering cliffs!
        let kh_harbor = geo_sample(&world, KHARBRANTH_CENTER + DVec2::new(-160.0, -277.0));
        let kh_apex = geo_sample(&world, KHARBRANTH_CENTER + DVec2::new(400.0, 692.0));
        let kh_cliff = geo_sample(&world, KHARBRANTH_CENTER + DVec2::new(740.0, -426.0));
        assert!(
            kh_harbor.is_water && kh_harbor.ground == Ground::Ocean,
            "Kharbranth SSW harbor must be Ocean, got {:?}",
            kh_harbor.ground
        );
        assert!(
            kh_apex.height > 120.0 && !kh_apex.is_water,
            "Kharbranth Conclave apex must climb > 120 m, got {}",
            kh_apex.height
        );
        assert!(
            kh_cliff.height > kh_apex.height + 50.0,
            "Kharbranth flanking cliff ({}) must tower above Conclave ({})",
            kh_cliff.height,
            kh_apex.height
        );

        // 4. Yeddaw Spiral Trenches: central mound intact, spiral slots carved -14..-18 m, farmland on top!
        let yd_center = geo_sample(&world, YEDDAW_CENTER);
        let base = crate::land::land(&world).base().unwrap();
        let mut yd_depth = 0.0f32;
        let mut yd_has_cobble = false;
        let mut yd_has_farm = false;
        // Walk along theta = 15° (midway between two radial spokes) to cross spiral trenches & inter-trench plains!
        for step in (170..=700).step_by(6) {
            let r = step as f64;
            let p = YEDDAW_CENTER + DVec2::new(r * 0.9659, r * 0.2588);
            let g = geo_sample(&world, p);
            yd_depth = yd_depth.max(base.height(p, 1.0) - g.height);
            if g.ground == Ground::Cobble {
                yd_has_cobble = true;
            }
            if g.ground == Ground::Farmland {
                yd_has_farm = true;
            }
        }
        assert!(yd_depth > 13.0, "Yeddaw trenches are {yd_depth} m deep");
        assert!((yd_center.height - base.height(YEDDAW_CENTER, 1.0)).abs() < 8.0);
        assert!(
            yd_has_cobble,
            "Yeddaw trench floors must have Ground::Cobble"
        );
        assert!(
            yd_has_farm,
            "Yeddaw inter-trench plain must have Ground::Farmland slit fields"
        );

        // 5. Rathalas (The Rift): deep E-W V-shaped canyon!
        let rath_rim = geo_sample(&world, RATHALAS_CENTER + DVec2::new(0.0, 260.0));
        let rath_floor = geo_sample(&world, RATHALAS_CENTER);
        assert!(
            rath_rim.height - rath_floor.height > 55.0,
            "Rathalas Rift canyon must drop > 55 m (rim={} vs floor={})",
            rath_rim.height,
            rath_floor.height
        );

        // 6. Narak 4 Chasm-Separated Plateaus: all 4 plateau tops high & dry, all 3 bridge gaps deep chasms!
        let p_two = geo_sample(&world, NARAK_CENTER + DVec2::new(-160.0, 0.0));
        let p_prime = geo_sample(&world, NARAK_CENTER + DVec2::new(160.0, -40.0));
        let p_four = geo_sample(&world, NARAK_CENTER + DVec2::new(-120.0, 270.0));
        let p_three = geo_sample(&world, NARAK_CENTER + DVec2::new(-340.0, -210.0));
        let gap_prime = geo_sample(&world, NARAK_CENTER + DVec2::new(-13.0, -15.0));
        let gap_four = geo_sample(&world, NARAK_CENTER + DVec2::new(-140.0, 145.0));
        let gap_three = geo_sample(&world, NARAK_CENTER + DVec2::new(-250.0, -105.0));
        for (name, p) in [
            ("Two", p_two),
            ("Prime", p_prime),
            ("Four", p_four),
            ("Three", p_three),
        ] {
            assert_eq!(
                p.ground,
                Ground::Cremstone,
                "Narak {name} plateau top must be Cremstone"
            );
        }
        for (name, gap) in [
            ("Prime", gap_prime),
            ("Four", gap_four),
            ("Three", gap_three),
        ] {
            assert!(
                p_two.height - gap.height > 40.0,
                "Narak chasm gap to {name} must drop > 40 m ({} vs {})",
                p_two.height,
                gap.height
            );
            assert!(
                !gap.is_water && gap.height >= 12.0,
                "Narak chasm gap to {name} must stay dry >= +12 m (no ocean flood!), got z={} water={}",
                gap.height,
                gap.is_water
            );
        }

        // 7. The Valley (Nightwatcher's Forest): open NE breach vs enclosing SW mountain wall!
        let val_floor = geo_sample(&world, NIGHTWATCHER_CENTER);
        // Crest of the natural range behind the valley.
        let val_sw_wall = (0..60)
            .map(|k| {
                let dir = DVec2::from_angle(3.4 + (k % 10) as f64 * 0.14);
                geo_sample(
                    &world,
                    NIGHTWATCHER_CENTER + dir * (12_000.0 + (k / 10) as f64 * 2_400.0),
                )
            })
            .max_by(|a, b| a.height.total_cmp(&b.height))
            .unwrap();
        let val_ne_breach =
            geo_sample(&world, NIGHTWATCHER_CENTER + DVec2::new(12_500.0, 15_500.0));
        assert!(
            val_sw_wall.height > val_floor.height + 120.0,
            "Nightwatcher Valley SW wall ({}) must tower above valley floor ({})",
            val_sw_wall.height,
            val_floor.height
        );
        assert!(
            val_sw_wall.height > val_ne_breach.height + 80.0,
            "Nightwatcher Valley NE breach ({}) must stay open relative to SW wall ({})",
            val_ne_breach.height,
            val_sw_wall.height
        );

        // 8. Urithiru warmth corona: bare dark stone right around Urithiru -> Snow beyond 2.4 km!
        let uri_core = geo_sample(&world, URITHIRU_CENTER + DVec2::new(300.0, 0.0));
        assert_ne!(
            uri_core.ground,
            Ground::Snow,
            "Urithiru inner warmth corona (<850 m) must be bare stone, not Snow!"
        );

        // 9. Akinah northern island: dry stone rosette at center, open ocean at r=1380 m spike ring!
        let ak_core = geo_sample(&world, AKINAH_CENTER);
        let ak_spike = geo_sample(&world, AKINAH_CENTER + DVec2::new(1_380.0, 0.0));
        assert!(
            !ak_core.is_water && ak_core.height > 4.0,
            "Akinah core must be dry land, got z={}",
            ak_core.height
        );
        assert!(
            ak_spike.is_water && ak_spike.ground == Ground::Ocean,
            "Akinah 1380 m spike ring must sit in open Ocean, got {:?} z={}",
            ak_spike.ground,
            ak_spike.height
        );

        // 10. Kasitor NW bay: golden city SE dry, all 4 Cusicesh pedestals in open ocean bay!
        let kas_city = geo_sample(&world, KASITOR_CENTER + DVec2::new(65.0, -45.0));
        let kas_ped = geo_sample(&world, KASITOR_CENTER + DVec2::new(-420.0, 340.0));
        assert!(
            !kas_city.is_water && kas_city.height >= 5.0,
            "Kasitor city core must be dry >= 5 m, got z={}",
            kas_city.height
        );
        assert!(
            kas_ped.is_water && kas_ped.ground == Ground::Ocean,
            "Kasitor Cusicesh pedestals must stand in Ocean, got {:?} z={}",
            kas_ped.ground,
            kas_ped.height
        );

        // 11. The Shallow Crypts: dry harbor town (y >= -65), clean southern ocean bay (y < -100)!
        let sc_town = geo_sample(&world, SHALLOW_CRYPTS_CENTER + DVec2::new(0.0, 20.0));
        let sc_bay = geo_sample(&world, SHALLOW_CRYPTS_CENTER + DVec2::new(0.0, -240.0));
        assert!(
            !sc_town.is_water && sc_town.height >= 6.0,
            "Shallow Crypts town must be dry >= 6 m, got z={}",
            sc_town.height
        );
        assert!(
            sc_bay.is_water && sc_bay.ground == Ground::Ocean,
            "Shallow Crypts southern bay must be Ocean, got {:?} z={}",
            sc_bay.ground,
            sc_bay.height
        );
    }
}
