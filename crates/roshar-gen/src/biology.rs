//! Layer 2 — Biological Generation.
//!
//! Computes `canopy` shading (`0..255`) at every LOD and scatters deterministic
//! Roshar flora (`Rockbud`, `Shalebark`, `Knobweed`, `Pralla`, `LavisPolyp`,
//! `StormTree`, `ShinOak`, `ShinPine`) at detailed LODs (`lod >= 9`), respecting
//! Layer 3 human clearing, agricultural farmland zones, and canonical regional
//! ecosystems across Roshar.

use glam::{DVec2, Vec2};
use roshar_pack::{Biome, FloraInstance, FloraSpecies, Ground, WorldPack};

use crate::{
    chasm_floor,
    geology::{GeoSample, misted_west_slope},
    habitation::EmitArea,
    noise::{fbm2, grad_noise2, hash2, smoothstep, splitmix64, u64_to_f32},
    valley,
};

const DRUNMU_BASIN_CENTER: DVec2 = DVec2::new(2_101_248.0, 962_560.0);

/// Shared Shinovar multi-scale forest density `[0..1]` blending broad lush woodland
/// groves (`240 m`) with distinct sunlit grassy meadow glades (`84 m`).
#[inline]
fn shinovar_forest_density(seed: u64, xy: DVec2) -> (f32, f32) {
    let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 240.0), 3, 2.05, 0.5);
    let glade = 0.5 + 0.5 * grad_noise2(seed ^ 0x61AD_E001, xy * (1.0 / 84.0));
    let stand = smoothstep(0.22, 0.44, grove);
    let open = smoothstep(0.24, 0.42, glade);
    (grove, stand * open)
}

/// Smooth radial weight `[0..1]` for Emul's Drunmu Basin towering pile-vine &
/// shivering-grass lowland belt around `(2_101_248, 962_560)`.
#[inline]
fn drunmu_basin_weight(xy: DVec2, geo: &GeoSample) -> f32 {
    if geo.height >= 390.0 {
        return 0.0;
    }
    let dx = xy.x - DRUNMU_BASIN_CENTER.x;
    let dy = xy.y - DRUNMU_BASIN_CENTER.y;
    if dx.abs() > 96_000.0 || dy.abs() > 96_000.0 {
        return 0.0;
    }
    let d = (dx * dx + dy * dy).sqrt() as f32;
    (1.0 - smoothstep(55_000.0, 95_000.0, d)) * (1.0 - smoothstep(320.0, 390.0, geo.height))
}

/// Deterministic plot hash selecting whether a Shinovar `88 m` farm plot is an
/// ordered fruit orchard (`true`, 45%) or an open wheat/sheep pasture with low
/// perimeter hedgerows (`false`, 55%).
#[inline]
fn shinovar_farm_plot(world_seed: u64, xy: DVec2) -> (bool, f32, f32) {
    let px = (xy.x / 88.0).floor() as i64;
    let py = (xy.y / 88.0).floor() as i64;
    let ux = (xy.x / 88.0).rem_euclid(1.0) as f32;
    let uy = (xy.y / 88.0).rem_euclid(1.0) as f32;
    let h = hash2(world_seed ^ 0x541A_04C4, px, py);
    (u64_to_f32(h) < 0.45, ux, uy)
}

/// True inside the sheltered western-slope Jokasha Monastery forest belt of the Horneater Peaks.
#[inline]
fn is_horneater_jokasha_belt(xy: DVec2, geo: &GeoSample) -> bool {
    geo.biome == Biome::HorneaterPeaks
        && geo.height < 1_800.0
        && xy.x >= 3_400_000.0
        && xy.x <= 3_560_000.0
        && xy.y >= 1_400_000.0
        && xy.y <= 1_700_000.0
}

/// Crop-row wave (14..18 m), faded to its mean before the vertex grid would alias it into stripes.
#[inline]
fn crop_rows(phase: f64, cell_size_m: f32) -> f32 {
    phase.sin() as f32 * (1.0 - smoothstep(1.5, 4.0, cell_size_m))
}

/// Compute per-vertex canopy shade (`0..255`) for distant canopy shell & ground tinting.
pub fn compute_canopy(
    seed: u64,
    xy: DVec2,
    geo: &GeoSample,
    final_ground: Ground,
    cleared: bool,
    cell_size_m: f32,
) -> u8 {
    if final_ground == Ground::Farmland {
        if geo.biome == Biome::Shinovar {
            let (is_orchard, _, _) = shinovar_farm_plot(seed, xy);
            let rows = 0.5 + 0.5 * crop_rows(xy.x * 0.35, cell_size_m);
            return if is_orchard {
                (132.0 + rows * 48.0) as u8
            } else {
                (78.0 + rows * 28.0) as u8
            };
        }
        // Cultivated lavis polyp / grain fields carry neat agricultural canopy.
        let rows = 0.5 + 0.5 * crop_rows(xy.x * 0.45, cell_size_m);
        return (110.0 + rows * 52.0) as u8;
    }
    if cleared || geo.is_water || final_ground.is_water() {
        return 0;
    }
    if final_ground.is_human_surface() {
        return 0;
    }

    // Use all neighbours. Dropping the third-heaviest biome makes a visible
    // seam where two runners-up exchange places at a three-way boundary.
    let mut canopy = 0.0;
    for (biome, &weight) in Biome::ALL.into_iter().zip(&geo.vegetation) {
        if weight > 0.0 {
            canopy += biome_canopy(seed, xy, geo, biome) * weight;
        }
    }
    (canopy * (1.0 - geo.tone.snow)).clamp(0.0, 255.0) as u8
}

fn biome_canopy(seed: u64, xy: DVec2, geo: &GeoSample, biome: Biome) -> f32 {
    let elev_fade = 1.0 - smoothstep(1450.0, 2300.0, geo.height);
    let lee_shelter =
        (geo.leeward * 0.72 + geo.lait_shelter * 0.92 + geo.wetness * 0.55).clamp(0.0, 1.0);
    // Highstorms scour exposed eastern hilltops while leeward hollows and banks thrive.
    let exposed = (1.0 - lee_shelter) * geo.macro_sample.storm;
    let sheltered = smoothstep(0.25, 0.55, geo.macro_sample.shin_w);
    let storm_damp = 1.0 - exposed * 0.62 * (1.0 - sheltered);

    let base = match biome {
        Biome::Shinovar => {
            // Real Earth-like lush forests interspersed with sunlit grassy glades.
            let (_, forest_density) = shinovar_forest_density(seed, xy);
            (42.0 + forest_density * 205.0) * elev_fade
        }
        Biome::NightwatcherValley => {
            // Closed-canopy ancient rainforest hollow without glades.
            let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 220.0), 3, 2.05, 0.5);
            (205.0 + grove * 50.0) * valley::growth(xy).0.max(0.12)
        }
        Biome::ReshiArchipelago => {
            // Dense tropical jungle blanketing Reshi islands & Tai-na backs.
            let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 220.0), 3, 2.05, 0.5);
            (118.0 + grove * 124.0) * elev_fade
        }
        Biome::AlethiHeartland | Biome::StormCoast => {
            let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 260.0), 3, 2.05, 0.5);
            let shelter_bonus = geo.lait_shelter * 125.0 + geo.leeward * 55.0 + geo.wetness * 95.0;
            (16.0 + grove * 44.0 + shelter_bonus) * elev_fade
        }
        Biome::ShatteredPlains => {
            // Wet chasm bottoms and sheltered rims support knobweed & shalebark; plateau tops have sparse rockbuds.
            let patch = 0.5 + 0.5 * grad_noise2(seed ^ 0x2718_2818, xy * (1.0 / 48.0));
            let chasm_lip =
                smoothstep(0.02, 0.12, geo.chasm) * (1.0 - smoothstep(0.14, 0.25, geo.chasm));
            let chasm_life = geo.chasm * 95.0
                + chasm_lip * 55.0
                + (1.0 - geo.chasm) * (12.0 + patch * 28.0 + geo.leeward * 24.0);
            chasm_life * elev_fade
        }
        Biome::VedenHighlands => {
            // Jah Keved / Babatharnam / Tu Bayla: lusher vine-draped valleys & sturdier tree stands than Alethkar!
            let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 240.0), 3, 2.05, 0.5);
            // Tu Fallia's green southern valleys taper off across the
            // surrounding highlands, independently of administrative lines.
            let d = xy.distance(DVec2::new(2_838_528.0, 1_380_000.0)) as f32;
            let tufallia_bonus = 26.0 * (1.0 - smoothstep(80_000.0, 190_000.0, d));
            (30.0
                + grove * 68.0
                + geo.lait_shelter * 138.0
                + geo.leeward * 80.0
                + geo.wetness * 90.0
                + tufallia_bonus)
                * elev_fade
        }
        Biome::MakabakSteppe => {
            let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 260.0), 3, 2.05, 0.5);
            let drunmu = drunmu_basin_weight(xy, geo);
            (18.0 + grove * 50.0 + geo.wetness * 92.0 + geo.leeward * 30.0 + drunmu * 88.0)
                * elev_fade
        }
        Biome::Purelake => {
            // Purelake islets & shoreline shoals carry reeds, gnarled trees, and rockbuds.
            let patch = 0.5 + 0.5 * grad_noise2(seed ^ 0x2718_2818, xy * (1.0 / 48.0));
            (48.0 + patch * 88.0) * elev_fade
        }
        Biome::Frostlands => {
            // Cold, pale, wind-scoured tundra with only tiny fist-sized rockbuds & brittle shrubs.
            let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 260.0), 3, 2.05, 0.5);
            (4.0 + grove * 12.0 + geo.lait_shelter * 36.0 + geo.wetness * 22.0) * elev_fade
        }
        Biome::StormBarrens => {
            // Unclaimed Hills: stark contrast between barren storm-blasted crests & lush emerald lait oases!
            let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 260.0), 3, 2.05, 0.5);
            let lait_oasis = smoothstep(0.35, 0.72, geo.lait_shelter) * 145.0;
            (6.0 + grove * 18.0 + lait_oasis + geo.wetness * 60.0) * elev_fade
        }
        Biome::HorneaterPeaks => {
            // Warm oasis grass & fruit-tree rings around geothermal pools + sheltered Jokasha western forest belt!
            let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 260.0), 3, 2.05, 0.5);
            let alpine_band = 1.0 - smoothstep(1250.0, 2050.0, geo.height);
            let belt = (xy - DVec2::new(3_480_000.0, 1_550_000.0)).abs();
            let jokasha = (62.0 + grove * 115.0)
                * (1.0 - smoothstep(1350.0, 1850.0, geo.height))
                * (1.0 - smoothstep(52_000.0, 96_000.0, belt.x as f32))
                * (1.0 - smoothstep(120_000.0, 180_000.0, belt.y as f32));
            let normal_canopy = (14.0 + grove * 80.0 + geo.wetness * 40.0) * alpine_band;
            let warm_rim = geo.geothermal * (145.0 + grove * 72.0);
            normal_canopy.max(warm_rim).max(jokasha)
        }
        Biome::MistedMountains => {
            // Crest-signed rain-shadow flora asymmetry: sparse stonewalker rock east vs lush forest west!
            let (west_slope, _) = misted_west_slope(xy);
            let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 240.0), 3, 2.05, 0.5);
            let east_band = 1.0 - smoothstep(1050.0, 1680.0, geo.height);
            let west_band = 1.0 - smoothstep(1350.0, 1950.0, geo.height);
            let east_can = (10.0 + grove * 36.0 + geo.leeward * 28.0) * east_band;
            let west_can = (58.0 + grove * 165.0 + geo.wetness * 48.0) * west_band;
            east_can * (1.0 - west_slope) + west_can * west_slope
        }
        Biome::TowerMountains => {
            let grove = 0.5 + 0.5 * fbm2(seed ^ 0x3141_5926, xy * (1.0 / 260.0), 3, 2.05, 0.5);
            let alpine_band = 1.0 - smoothstep(1250.0, 2050.0, geo.height);
            (18.0 + grove * 95.0 + geo.wetness * 45.0) * alpine_band
        }
        Biome::AimianRuins | Biome::Ocean => 0.0,
    };

    base * storm_damp
}

/// Side of the blocks that share one tree lattice spacing. Object cells of every tier are aligned to it.
pub const FLORA_BLOCK_M: f64 = 128.0;

/// Scatter the canopy trees (ShinOak, ShinPine, StormTree) of one `FLORA_BLOCK_M` block.
///
/// `surface_query(xy)` returns `(GeoSample, final_height, final_ground, cleared)`
/// after Layer 3 human modification has been applied (evaluated once per candidate).
pub fn scatter_trees<F>(
    world: &WorldPack,
    block: EmitArea,
    surface_query: &mut F,
    out: &mut Vec<FloraInstance>,
) where
    F: FnMut(DVec2) -> (GeoSample, f32, Ground, bool),
{
    let (center_geo, _, _, _) = surface_query(block.origin + DVec2::splat(block.size * 0.5));
    let tree_cell = match center_geo.biome {
        Biome::AimianRuins => return,
        Biome::NightwatcherValley => 6.2,
        Biome::Shinovar => 7.2,
        Biome::ReshiArchipelago => 9.5,
        _ => 14.0,
    };
    scatter_tree_tier(
        world.seed ^ 0xF100_0001,
        world.seed,
        block,
        tree_cell,
        surface_query,
        out,
    );
}

/// Scatter shrubs, reeds, rockbuds and crops: everything below the canopy trees.
pub fn scatter_undergrowth<F>(
    world: &WorldPack,
    block: EmitArea,
    surface_query: &mut F,
    out: &mut Vec<FloraInstance>,
) where
    F: FnMut(DVec2) -> (GeoSample, f32, Ground, bool),
{
    scatter_shrub_tier(
        world.seed ^ 0xF100_0002,
        world.seed,
        block,
        6.2,
        surface_query,
        out,
    );
    scatter_ground_tier(
        world.seed ^ 0xF100_0003,
        world.seed,
        block,
        3.5,
        surface_query,
        out,
    );
}

fn scatter_tree_tier<F>(
    tier_seed: u64,
    world_seed: u64,
    block: EmitArea,
    cell_m: f64,
    surface_query: &mut F,
    out: &mut Vec<FloraInstance>,
) where
    F: FnMut(DVec2) -> (GeoSample, f32, Ground, bool),
{
    let origin = block.origin;
    let max_xy = origin + DVec2::splat(block.size);
    let ix0 = (origin.x / cell_m).floor() as i64;
    let iy0 = (origin.y / cell_m).floor() as i64;
    let ix1 = (max_xy.x / cell_m).floor() as i64;
    let iy1 = (max_xy.y / cell_m).floor() as i64;

    for iy in iy0..=iy1 {
        for ix in ix0..=ix1 {
            let h = hash2(tier_seed, ix, iy);
            let roll = u64_to_f32(h);
            if roll > 0.90 {
                continue;
            }
            let h2 = splitmix64(h);
            let h3 = splitmix64(h2);
            let wx = (ix as f64 + 0.10 + 0.80 * u64_to_f32(h2) as f64) * cell_m;
            let wy = (iy as f64 + 0.10 + 0.80 * u64_to_f32(h3) as f64) * cell_m;
            // Crop and orchard rows snap to the lattice centre, everything else keeps the jittered
            // position. The block containing the final position owns the plant.
            let xy = DVec2::new(wx, wy);
            let row = DVec2::new((ix as f64 + 0.5) * cell_m, (iy as f64 + 0.5) * cell_m);
            let (owns, owns_row) = (block.contains(xy), block.contains(row));
            if !owns && !owns_row {
                continue;
            }
            let (geo, z, ground, cleared) = surface_query(xy);

            // Scouring-blasted Aimia has zero living flora!
            if geo.biome == Biome::AimianRuins {
                continue;
            }

            // Shinovar ordered fruit-tree orchards (`ShinOak` rows on 45% of Shin Farmland plots;
            // NEVER spawn alien LavisPolyp in Shinovar!).
            if ground == Ground::Farmland {
                if geo.biome == Biome::Shinovar && !cleared {
                    let (is_orchard, ux, uy) = shinovar_farm_plot(world_seed, xy);
                    if owns_row
                        && is_orchard
                        && ux > 0.10
                        && ux < 0.90
                        && uy > 0.10
                        && uy < 0.90
                        && roll < 0.82
                    {
                        let (row_wx, row_wy) = (row.x, row.y);
                        let (_, rz, rg, rc) = surface_query(DVec2::new(row_wx, row_wy));
                        if rg == Ground::Farmland && !rc {
                            let h4 = splitmix64(h3);
                            let h5 = splitmix64(h4);
                            let height = 5.2 + 2.2 * u64_to_f32(h4);
                            let radius = 2.5 + 0.9 * u64_to_f32(h5);
                            out.push(FloraInstance {
                                pos: Vec2::new(
                                    (row_wx - origin.x) as f32,
                                    (row_wy - origin.y) as f32,
                                ),
                                z: rz,
                                height,
                                radius,
                                species: FloraSpecies::ShinOak,
                                yaw: u64_to_f32(splitmix64(h5)) * std::f32::consts::TAU,
                                seed: (h & 0xFFFF) as u16,
                            });
                        }
                    }
                }
                continue;
            }
            if !owns {
                continue;
            }

            // Purelake trees STRICTLY restricted to emergent shore & islet margins (`height > 0.30`
            // and dry/immediate shoreline) so ZERO trees ever float out in open Purelake water!
            if geo.biome == Biome::Purelake {
                let on_emergent_shore = !cleared
                    && !ground.is_human_surface()
                    && geo.height > 0.30
                    && (!geo.is_water || geo.shore_sdf_m <= 1.2);
                if on_emergent_shore && roll <= if !geo.is_water { 0.22 } else { 0.08 } {
                    let h4 = splitmix64(h3);
                    let h5 = splitmix64(h4);
                    let h6 = splitmix64(h5);
                    let height = 4.8 + 4.4 * u64_to_f32(h5);
                    let radius = 2.2 + 1.6 * u64_to_f32(h6);
                    out.push(FloraInstance {
                        pos: Vec2::new((wx - origin.x) as f32, (wy - origin.y) as f32),
                        z: if geo.is_water { z.min(0.55) - 0.12 } else { z },
                        height,
                        radius,
                        species: FloraSpecies::StormTree,
                        yaw: u64_to_f32(splitmix64(h4 ^ 0x904E)) * std::f32::consts::TAU,
                        seed: (h & 0xFFFF) as u16,
                    });
                }
                continue;
            }

            let is_warm_rim = geo.geothermal > 0.20;
            if cleared
                || ground.is_water()
                || ground.is_human_surface()
                || ground == Ground::Snow
                || geo.is_water
                || (geo.chasm > 0.12 && geo.chasm < 0.72)
                || (!is_warm_rim && geo.height > 2050.0)
                || geo.height > 3700.0
                // Nothing tall roots on rock walls.
                || geo.slope > 0.62
            {
                continue;
            }

            let h4 = splitmix64(h3);
            let h5 = splitmix64(h4);
            let h6 = splitmix64(h5);

            let chosen = match geo.biome {
                Biome::Shinovar => {
                    // Varied dense multi-height ShinOak & ShinPine stands (7..24 m)
                    // interspersed with natural sunlit forest glades and meadows!
                    let (_, forest_density) = shinovar_forest_density(world_seed, xy);
                    let prob = (0.06 + forest_density * 0.79).min(0.85);
                    if roll > prob {
                        None
                    } else {
                        let stand_pine = 0.5
                            + 0.5 * fbm2(world_seed ^ 0x5411_91AE, xy * (1.0 / 160.0), 2, 2.0, 0.5);
                        let elev_pine = smoothstep(320.0, 820.0, geo.height) * 0.42;
                        let pine_chance = (stand_pine * 0.68 + elev_pine).clamp(0.20, 0.86);

                        let u_h = u64_to_f32(h5);
                        let u_r = u64_to_f32(h6);
                        let maturity =
                            (0.28 * forest_density + 0.72 * u_h.powf(0.92)).clamp(0.0, 1.0);

                        if u64_to_f32(h4) < pine_chance {
                            let height = (7.2 + 16.8 * maturity).clamp(7.0, 24.0);
                            let radius = height * (0.21 + 0.10 * u_r);
                            Some((FloraSpecies::ShinPine, height, radius))
                        } else {
                            let height = (7.0 + 15.5 * maturity).clamp(7.0, 23.0);
                            let radius = height * (0.35 + 0.15 * u_r);
                            Some((FloraSpecies::ShinOak, height, radius))
                        }
                    }
                }
                Biome::NightwatcherValley => {
                    // 100% closed-canopy dense ancient rainforest: towering gnarled ShinOak,
                    // tall ShinPine, and wound-together StormTree trunks (no sunlit open glades!).
                    if roll > 0.86 * valley::growth(xy).0 {
                        None
                    } else {
                        let pick = u64_to_f32(h4);
                        let u_h = u64_to_f32(h5);
                        let u_r = u64_to_f32(h6);
                        if pick < 0.52 {
                            let height = 14.0 + 11.5 * u_h;
                            let radius = height * (0.40 + 0.12 * u_r);
                            Some((FloraSpecies::ShinOak, height, radius))
                        } else if pick < 0.78 {
                            let height = 14.5 + 10.0 * u_h;
                            let radius = height * (0.24 + 0.08 * u_r);
                            Some((FloraSpecies::ShinPine, height, radius))
                        } else {
                            let height = 10.0 + 8.5 * u_h;
                            let radius = height * (0.34 + 0.12 * u_r);
                            Some((FloraSpecies::StormTree, height, radius))
                        }
                    }
                }
                Biome::MistedMountains => {
                    // Crest-signed rain-shadow flora asymmetry:
                    // East flank -> stunted storm-hardened StormTree;
                    // West flank -> dense tiered alpine ShinPine + lush ShinOak slope forest!
                    let (west_slope, _) = misted_west_slope(xy);
                    let grove = 0.5
                        + 0.5 * fbm2(world_seed ^ 0x3141_5926, xy * (1.0 / 240.0), 3, 2.05, 0.5);
                    if west_slope < 0.45 {
                        // Storm-exposed eastern cliff: sparse stunted StormTree below 1650 m.
                        let prob = smoothstep(0.45, 0.82, grove)
                            * (1.0 - smoothstep(1100.0, 1650.0, geo.height))
                            * (0.08 + 0.22 * geo.leeward + 0.15 * geo.wetness);
                        if roll > prob {
                            None
                        } else {
                            let height = 3.5 + 4.0 * u64_to_f32(h5);
                            let radius = 1.8 + 1.4 * u64_to_f32(h6);
                            Some((FloraSpecies::StormTree, height, radius))
                        }
                    } else {
                        // Sheltered western slope: lush ShinPine (1050..1850 m) -> mixed ShinPine+ShinOak (<1150 m)!
                        let prob = (0.30 + 0.44 * grove)
                            * (1.0 - smoothstep(1450.0, 1900.0, geo.height))
                            * smoothstep(0.40, 0.68, west_slope);
                        if roll > prob {
                            None
                        } else {
                            let oak_chance = (1.0 - smoothstep(750.0, 1200.0, geo.height)) * 0.52;
                            if u64_to_f32(h4) < oak_chance {
                                let height = 9.0 + 12.0 * u64_to_f32(h5);
                                let radius = height * (0.34 + 0.12 * u64_to_f32(h6));
                                Some((FloraSpecies::ShinOak, height, radius))
                            } else {
                                let height = 9.5 + 13.0 * u64_to_f32(h5);
                                let radius = height * (0.22 + 0.08 * u64_to_f32(h6));
                                Some((FloraSpecies::ShinPine, height, radius))
                            }
                        }
                    }
                }
                Biome::TowerMountains => {
                    let grove = 0.5
                        + 0.5 * fbm2(world_seed ^ 0x3141_5926, xy * (1.0 / 260.0), 3, 2.05, 0.5);
                    let prob = smoothstep(0.42, 0.78, grove)
                        * (1.0 - smoothstep(1250.0, 1950.0, geo.height))
                        * (0.24 + 0.34 * geo.leeward + 0.25 * geo.wetness);
                    if roll > prob {
                        None
                    } else {
                        let height = 8.0 + 11.5 * u64_to_f32(h5);
                        let radius = height * (0.22 + 0.08 * u64_to_f32(h6));
                        Some((FloraSpecies::ShinPine, height, radius))
                    }
                }
                Biome::HorneaterPeaks => {
                    // Lush fruit-tree & StormTree groves around warm geothermal caldera oases,
                    // plus dense sheltered western-slope Jokasha Monastery pine/tree forest!
                    if is_warm_rim {
                        let prob = (0.22 + geo.geothermal * 0.36).min(0.55);
                        if roll <= prob {
                            if u64_to_f32(h4) < 0.45 && ground == Ground::ShinGrass {
                                let height = 4.6 + 3.6 * u64_to_f32(h5);
                                let radius = 2.4 + 1.6 * u64_to_f32(h6);
                                Some((FloraSpecies::ShinOak, height, radius))
                            } else {
                                Some((
                                    FloraSpecies::StormTree,
                                    4.0 + 4.8 * u64_to_f32(h5),
                                    2.1 + 1.8 * u64_to_f32(h6),
                                ))
                            }
                        } else {
                            None
                        }
                    } else if is_horneater_jokasha_belt(xy, &geo) {
                        let grove = 0.5
                            + 0.5
                                * fbm2(world_seed ^ 0x3141_5926, xy * (1.0 / 240.0), 3, 2.05, 0.5);
                        let prob =
                            (0.24 + 0.34 * grove) * (1.0 - smoothstep(1380.0, 1800.0, geo.height));
                        if roll <= prob {
                            if u64_to_f32(h4) < 0.72 {
                                let height = 8.5 + 11.5 * u64_to_f32(h5);
                                let radius = height * (0.22 + 0.08 * u64_to_f32(h6));
                                Some((FloraSpecies::ShinPine, height, radius))
                            } else {
                                Some((
                                    FloraSpecies::StormTree,
                                    5.5 + 6.5 * u64_to_f32(h5),
                                    2.5 + 2.0 * u64_to_f32(h6),
                                ))
                            }
                        } else {
                            None
                        }
                    } else if geo.height < 1850.0 && (geo.leeward > 0.35 || geo.wetness > 0.45) {
                        let grove = 0.5
                            + 0.5
                                * fbm2(world_seed ^ 0x3141_5926, xy * (1.0 / 260.0), 3, 2.05, 0.5);
                        let prob = smoothstep(0.42, 0.78, grove) * 0.32;
                        if roll <= prob {
                            let height = 7.5 + 10.0 * u64_to_f32(h5);
                            let radius = height * (0.22 + 0.08 * u64_to_f32(h6));
                            Some((FloraSpecies::ShinPine, height, radius))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                Biome::ReshiArchipelago => {
                    // Dense tropical jungle interior on Reshi Isles & Tai-na backs!
                    let grove = 0.5
                        + 0.5 * fbm2(world_seed ^ 0x3141_5926, xy * (1.0 / 220.0), 3, 2.05, 0.5);
                    let shelter = (geo.lait_shelter * 0.75 + geo.wetness * 0.65).clamp(0.0, 1.0);
                    let prob = (0.48 + shelter * 0.34) * smoothstep(0.12, 0.55, grove);
                    if roll > prob {
                        None
                    } else if u64_to_f32(h4) < 0.32 {
                        let height = 7.5 + 7.5 * u64_to_f32(h5);
                        let radius = height * (0.36 + 0.12 * u64_to_f32(h6));
                        Some((FloraSpecies::ShinOak, height, radius))
                    } else {
                        Some((
                            FloraSpecies::StormTree,
                            6.0 + 7.5 * u64_to_f32(h5),
                            2.8 + 2.4 * u64_to_f32(h6),
                        ))
                    }
                }
                Biome::Frostlands => {
                    // Canonical Frostlands (*WoR* Ch. 13): NO tall trees — only dwarf rockbuds & brittle shrubs!
                    None
                }
                Biome::StormBarrens => {
                    // Unclaimed Hills: stark contrast — zero trees on exposed ridges, lush groves inside lait oases!
                    if geo.lait_shelter > 0.42 || geo.wetness > 0.62 {
                        let grove = 0.5
                            + 0.5
                                * fbm2(world_seed ^ 0x3141_5926, xy * (1.0 / 220.0), 3, 2.05, 0.5);
                        let prob = (0.28 + geo.lait_shelter * 0.46) * smoothstep(0.18, 0.60, grove);
                        if roll <= prob {
                            Some((
                                FloraSpecies::StormTree,
                                4.0 + 5.8 * u64_to_f32(h5),
                                2.2 + 2.0 * u64_to_f32(h6),
                            ))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                Biome::AlethiHeartland
                | Biome::VedenHighlands
                | Biome::StormCoast
                | Biome::MakabakSteppe => {
                    let grove = 0.5
                        + 0.5 * fbm2(world_seed ^ 0x3141_5926, xy * (1.0 / 260.0), 3, 2.05, 0.5);
                    let shelter =
                        (geo.lait_shelter * 0.95 + geo.leeward * 0.65 + geo.wetness * 0.72)
                            .clamp(0.0, 1.0);
                    let exposed_penalty =
                        if geo.macro_sample.shin_w < 0.4 && geo.macro_sample.storm > 0.35 {
                            smoothstep(0.14, 0.48, shelter)
                        } else {
                            1.0
                        };
                    let base_p = if geo.biome == Biome::VedenHighlands {
                        if geo.nation_id == 11 { 0.14 } else { 0.12 }
                    } else {
                        0.04
                    };
                    let prob = ((base_p + shelter * 0.54) * exposed_penalty)
                        * smoothstep(0.24, 0.68, grove);
                    if roll > prob {
                        None
                    } else if geo.biome == Biome::MakabakSteppe && geo.nation_id == 16 {
                        // Tashikk slender tall "drop-dead" storm-trees!
                        Some((
                            FloraSpecies::StormTree,
                            7.0 + 5.5 * u64_to_f32(h5),
                            1.4 + 0.85 * u64_to_f32(h6),
                        ))
                    } else {
                        Some((
                            FloraSpecies::StormTree,
                            4.5 + 6.4 * u64_to_f32(h5),
                            2.4 + 2.3 * u64_to_f32(h6),
                        ))
                    }
                }
                _ => None,
            };

            if let Some((species, height, radius)) = chosen {
                out.push(FloraInstance {
                    pos: Vec2::new((wx - origin.x) as f32, (wy - origin.y) as f32),
                    z,
                    height,
                    radius,
                    species,
                    yaw: u64_to_f32(splitmix64(h4 ^ 0xA5A5)) * std::f32::consts::TAU,
                    seed: (h & 0xFFFF) as u16,
                });
            }
        }
    }
}

fn scatter_shrub_tier<F>(
    tier_seed: u64,
    world_seed: u64,
    block: EmitArea,
    cell_m: f64,
    surface_query: &mut F,
    out: &mut Vec<FloraInstance>,
) where
    F: FnMut(DVec2) -> (GeoSample, f32, Ground, bool),
{
    let origin = block.origin;
    let max_xy = origin + DVec2::splat(block.size);
    let ix0 = (origin.x / cell_m).floor() as i64;
    let iy0 = (origin.y / cell_m).floor() as i64;
    let ix1 = (max_xy.x / cell_m).floor() as i64;
    let iy1 = (max_xy.y / cell_m).floor() as i64;

    for iy in iy0..=iy1 {
        for ix in ix0..=ix1 {
            let h = hash2(tier_seed, ix, iy);
            let roll = u64_to_f32(h);
            if roll > 0.82 {
                continue;
            }
            let h2 = splitmix64(h);
            let h3 = splitmix64(h2);
            let wx = (ix as f64 + 0.1 + 0.8 * u64_to_f32(h2) as f64) * cell_m;
            let wy = (iy as f64 + 0.1 + 0.8 * u64_to_f32(h3) as f64) * cell_m;
            // Crop and orchard rows snap to the lattice centre, everything else keeps the jittered
            // position. The block containing the final position owns the plant.
            let xy = DVec2::new(wx, wy);
            let row = DVec2::new((ix as f64 + 0.5) * cell_m, (iy as f64 + 0.5) * cell_m);
            let (owns, owns_row) = (block.contains(xy), block.contains(row));
            if !owns && !owns_row {
                continue;
            }
            let (geo, z, ground, cleared) = surface_query(xy);

            // Scouring-blasted Aimia has zero living flora!
            if geo.biome == Biome::AimianRuins {
                continue;
            }

            if ground == Ground::Farmland {
                if geo.biome == Biome::Shinovar {
                    // Shinovar pastures: low trimmed perimeter hedgerows ONLY along plot edges
                    // (ZERO alien LavisPolyp in Shinovar!).
                    let (is_orchard, ux, uy) = shinovar_farm_plot(world_seed, xy);
                    let on_hedge = !is_orchard
                        && (!(0.11..=0.89).contains(&ux) || !(0.11..=0.89).contains(&uy))
                        && !cleared;
                    if owns && on_hedge && roll < 0.58 {
                        let h4 = splitmix64(h3);
                        out.push(FloraInstance {
                            pos: Vec2::new((wx - origin.x) as f32, (wy - origin.y) as f32),
                            z,
                            height: 1.15 + 0.45 * u64_to_f32(h4),
                            radius: 0.95 + 0.35 * u64_to_f32(splitmix64(h4)),
                            species: FloraSpecies::Shalebark,
                            yaw: u64_to_f32(h2) * std::f32::consts::TAU,
                            seed: (h & 0xFFFF) as u16,
                        });
                    }
                    continue;
                }
                // Lush ordered LavisPolyp crop rows visible already at LOD 10 on Rosharan farmland!
                if owns_row && roll < 0.72 {
                    let (row_wx, row_wy) = (row.x, row.y);
                    let (_, rz, rg, _) = surface_query(DVec2::new(row_wx, row_wy));
                    if rg == Ground::Farmland {
                        let h4 = splitmix64(h3);
                        out.push(FloraInstance {
                            pos: Vec2::new((row_wx - origin.x) as f32, (row_wy - origin.y) as f32),
                            z: rz,
                            height: 1.45 + 1.05 * u64_to_f32(h4),
                            radius: 0.70 + 0.38 * u64_to_f32(splitmix64(h4)),
                            species: FloraSpecies::LavisPolyp,
                            yaw: u64_to_f32(h2) * std::f32::consts::TAU,
                            seed: (h & 0xFFFF) as u16,
                        });
                    }
                }
                continue;
            }
            if !owns {
                continue;
            }

            // Purelake aquatic Knobweed reeds & Rockbud clusters strictly hugging emergent shores & islets!
            if geo.biome == Biome::Purelake {
                let on_emergent_shore = !cleared
                    && !ground.is_human_surface()
                    && geo.height > 0.30
                    && (!geo.is_water || geo.shore_sdf_m <= 2.2);
                let prob = if !geo.is_water { 0.38 } else { 0.22 };
                if on_emergent_shore && roll < prob {
                    let h4 = splitmix64(h3);
                    let h5 = splitmix64(h4);
                    let pick = u64_to_f32(h4);
                    let (sp, height, radius) = if pick < 0.72 {
                        (
                            FloraSpecies::Knobweed,
                            1.4 + 1.8 * u64_to_f32(h5),
                            0.48 + 0.35 * u64_to_f32(splitmix64(h5)),
                        )
                    } else {
                        (
                            FloraSpecies::Rockbud,
                            0.65 + 0.85 * u64_to_f32(h5),
                            0.78 + 0.72 * u64_to_f32(splitmix64(h5)),
                        )
                    };
                    out.push(FloraInstance {
                        pos: Vec2::new((wx - origin.x) as f32, (wy - origin.y) as f32),
                        z: if geo.is_water { z.min(0.55) - 0.08 } else { z },
                        height,
                        radius,
                        species: sp,
                        yaw: u64_to_f32(splitmix64(h4 ^ 0x3C3C)) * std::f32::consts::TAU,
                        seed: (h & 0xFFFF) as u16,
                    });
                }
                continue;
            }

            let is_warm_rim = geo.geothermal > 0.16;
            if cleared
                || ground.is_water()
                || ground.is_human_surface()
                || ground == Ground::Snow
                || geo.is_water
                || (geo.chasm > 0.15 && geo.chasm < 0.72)
                || (!is_warm_rim && geo.height > 2150.0)
                || geo.height > 3750.0
            {
                continue;
            }

            if geo.chasm >= 0.72
                && u64_to_f32(splitmix64(h3 ^ 0xC4A5)) > chasm_floor::growth(&geo, xy)
            {
                continue;
            }
            let h4 = splitmix64(h3);
            let h5 = splitmix64(h4);
            let pick = u64_to_f32(h4);

            let is_chasm_lip = geo.chasm > 0.03 && geo.chasm <= 0.15;
            let drunmu = drunmu_basin_weight(xy, &geo);
            let chosen = if geo.biome == Biome::NightwatcherValley {
                // Impenetrable rainforest mid-story: giant Pralla fronds, Knobweed stalks & mossy Shalebark!
                if roll < 0.74 * valley::growth(xy).1 {
                    if pick < 0.45 {
                        Some((
                            FloraSpecies::Pralla,
                            1.1 + 1.3 * u64_to_f32(h5),
                            1.2 + 0.9 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else if pick < 0.74 {
                        Some((
                            FloraSpecies::Knobweed,
                            2.2 + 2.4 * u64_to_f32(h5),
                            0.70 + 0.55 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else {
                        Some((
                            FloraSpecies::Shalebark,
                            1.6 + 2.0 * u64_to_f32(h5),
                            1.4 + 1.1 * u64_to_f32(splitmix64(h5)),
                        ))
                    }
                } else {
                    None
                }
            } else if geo.biome == Biome::Shinovar {
                // Understory shrubs concentrated along forest edges & woodland floor
                // (leaving open sunlit meadows clean and grassy!).
                let (_, forest_density) = shinovar_forest_density(world_seed, xy);
                let edge_prob = 0.04 + forest_density * 0.18;
                if roll < edge_prob {
                    Some((
                        FloraSpecies::Shalebark,
                        1.1 + 1.3 * u64_to_f32(h5),
                        1.0 + 0.9 * u64_to_f32(splitmix64(h5)),
                    ))
                } else {
                    None
                }
            } else if drunmu > 0.22 {
                // Emul Drunmu Basin: towering pile-vines (`Knobweed` 3.0..5.4 m + lush `Pralla`)!
                let prob = 0.25 + drunmu * 0.48;
                if roll < prob {
                    if pick < 0.62 {
                        Some((
                            FloraSpecies::Knobweed,
                            3.0 + 2.4 * u64_to_f32(h5),
                            0.85 + 0.55 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else if pick < 0.88 {
                        Some((
                            FloraSpecies::Pralla,
                            1.2 + 1.1 * u64_to_f32(h5),
                            1.1 + 0.85 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else {
                        Some((
                            FloraSpecies::Shalebark,
                            1.5 + 1.8 * u64_to_f32(h5),
                            1.2 + 0.95 * u64_to_f32(splitmix64(h5)),
                        ))
                    }
                } else {
                    None
                }
            } else if geo.biome == Biome::Frostlands {
                // Frostlands (*WoR* Ch. 13): dwarf 0.42× fist-sized Rockbuds & spindly crack-hugging Shalebark!
                let shelter = (geo.leeward * 0.75 + geo.lait_shelter * 0.95 + geo.wetness * 0.45)
                    .clamp(0.0, 1.0);
                let prob = 0.06 + shelter * 0.26;
                if roll < prob {
                    if shelter > 0.30 && pick < 0.50 {
                        Some((
                            FloraSpecies::Shalebark,
                            (1.1 + 1.4 * u64_to_f32(h5)) * 0.52,
                            (0.95 + 0.85 * u64_to_f32(splitmix64(h5))) * 0.52,
                        ))
                    } else {
                        Some((
                            FloraSpecies::Rockbud,
                            (0.65 + 0.65 * u64_to_f32(h5)) * 0.42,
                            (0.75 + 0.65 * u64_to_f32(splitmix64(h5))) * 0.42,
                        ))
                    }
                } else {
                    None
                }
            } else if geo.biome == Biome::ReshiArchipelago {
                // Dense Reshi tropical jungle undergrowth & pink/yellow shalebark mounds!
                if roll < 0.68 {
                    if pick < 0.48 {
                        Some((
                            FloraSpecies::Shalebark,
                            1.4 + 2.1 * u64_to_f32(h5),
                            1.2 + 1.1 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else if pick < 0.78 {
                        Some((
                            FloraSpecies::Pralla,
                            0.9 + 1.1 * u64_to_f32(h5),
                            1.0 + 0.85 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else {
                        Some((
                            FloraSpecies::Rockbud,
                            0.85 + 1.2 * u64_to_f32(h5),
                            0.95 + 1.0 * u64_to_f32(splitmix64(h5)),
                        ))
                    }
                } else {
                    None
                }
            } else if is_warm_rim {
                // Horneater Peaks geothermal pool rims: lush oasis vegetation around warm caldera lakes!
                let prob = (0.42 + geo.geothermal * 0.40).min(0.76);
                if roll < prob {
                    if geo.wetness > 0.68 && pick < 0.34 {
                        Some((
                            FloraSpecies::Knobweed,
                            1.5 + 1.9 * u64_to_f32(h5),
                            0.55 + 0.45 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else if pick < 0.64 {
                        Some((
                            FloraSpecies::Shalebark,
                            1.2 + 1.7 * u64_to_f32(h5),
                            1.1 + 0.95 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else if pick < 0.84 {
                        Some((
                            FloraSpecies::Pralla,
                            0.85 + 0.95 * u64_to_f32(h5),
                            1.0 + 0.85 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else {
                        Some((
                            FloraSpecies::Rockbud,
                            0.85 + 1.25 * u64_to_f32(h5),
                            1.0 + 1.0 * u64_to_f32(splitmix64(h5)),
                        ))
                    }
                } else {
                    None
                }
            } else if geo.chasm >= 0.72
                || is_chasm_lip
                || geo.wetness > 0.42
                || geo.lait_shelter > 0.48
            {
                // Wet chasm bottoms/lips, riverbanks, creek margins, lait floors & cliff bases -> lush Knobweed & Shalebark!
                let prob = if is_chasm_lip {
                    0.50
                } else if geo.wetness > 0.48 || geo.lait_shelter > 0.55 {
                    0.74
                } else {
                    0.62
                };
                if roll < prob {
                    if pick < 0.56 {
                        Some((
                            FloraSpecies::Knobweed,
                            1.8 + 2.5 * u64_to_f32(h5),
                            0.65 + 0.55 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else if pick < 0.88 {
                        Some((
                            FloraSpecies::Shalebark,
                            1.4 + 2.2 * u64_to_f32(h5),
                            1.2 + 1.1 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else {
                        Some((
                            FloraSpecies::Rockbud,
                            0.95 + 1.35 * u64_to_f32(h5),
                            1.05 + 1.1 * u64_to_f32(splitmix64(h5)),
                        ))
                    }
                } else {
                    None
                }
            } else if geo.biome == Biome::MistedMountains {
                // Misted Mountains crest-signed understory: tight Rockbuds east vs lush Pralla/Shalebark west!
                let (west_slope, _) = misted_west_slope(xy);
                if west_slope > 0.50 {
                    let prob = 0.22 + 0.34 * west_slope;
                    if roll < prob {
                        if pick < 0.52 {
                            Some((
                                FloraSpecies::Pralla,
                                0.85 + 0.95 * u64_to_f32(h5),
                                0.95 + 0.85 * u64_to_f32(splitmix64(h5)),
                            ))
                        } else {
                            Some((
                                FloraSpecies::Shalebark,
                                1.2 + 1.6 * u64_to_f32(h5),
                                1.0 + 0.95 * u64_to_f32(splitmix64(h5)),
                            ))
                        }
                    } else {
                        None
                    }
                } else if roll < 0.10 + geo.leeward * 0.22 {
                    Some((
                        FloraSpecies::Rockbud,
                        0.55 + 0.65 * u64_to_f32(h5),
                        0.72 + 0.65 * u64_to_f32(splitmix64(h5)),
                    ))
                } else {
                    None
                }
            } else {
                // Exposed eastern/central Roshar (`shin_w < 0.4`):
                // strongly cluster Shalebark, draped Pralla (Jah Keved!), & Rockbud in leeward shelter.
                let shelter = (geo.leeward * 0.75 + geo.lait_shelter * 0.95 + geo.wetness * 0.50)
                    .clamp(0.0, 1.0);
                let wind_scoured = geo.macro_sample.shin_w < 0.4
                    && geo.macro_sample.storm > 0.35
                    && shelter < 0.22;
                if wind_scoured {
                    let scoured_scale = if geo.biome == Biome::StormBarrens {
                        0.48
                    } else {
                        1.0
                    };
                    if roll < 0.085 {
                        Some((
                            FloraSpecies::Rockbud,
                            (0.55 + 0.50 * u64_to_f32(h5)) * scoured_scale,
                            (0.72 + 0.60 * u64_to_f32(splitmix64(h5))) * scoured_scale,
                        ))
                    } else {
                        None
                    }
                } else if geo.biome == Biome::VedenHighlands {
                    // Jah Keved & Tu Fallia: ubiquitous draped vines (Pralla) & lush sheltered Shalebark!
                    let prob = (0.22 + shelter * 0.56).min(0.76);
                    if roll > prob {
                        None
                    } else if (geo.leeward > 0.30 || (geo.nation_id == 12 && xy.y < 1_450_000.0))
                        && pick < 0.46
                    {
                        Some((
                            FloraSpecies::Pralla,
                            0.95 + 1.15 * u64_to_f32(h5),
                            1.1 + 0.95 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else if pick < 0.78 {
                        Some((
                            FloraSpecies::Shalebark,
                            1.4 + 2.2 * u64_to_f32(h5),
                            1.2 + 1.1 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else {
                        Some((
                            FloraSpecies::Rockbud,
                            0.85 + 1.3 * u64_to_f32(h5),
                            0.95 + 1.15 * u64_to_f32(splitmix64(h5)),
                        ))
                    }
                } else {
                    let prob = match geo.biome {
                        Biome::StormBarrens => 0.06 + shelter * 0.44,
                        Biome::TowerMountains | Biome::HorneaterPeaks => 0.06 + shelter * 0.26,
                        _ => 0.10 + shelter * 0.50,
                    };
                    if roll > prob {
                        None
                    } else if shelter > 0.28 && pick < 0.62 {
                        Some((
                            FloraSpecies::Shalebark,
                            1.3 + 2.1 * u64_to_f32(h5),
                            1.1 + 1.1 * u64_to_f32(splitmix64(h5)),
                        ))
                    } else {
                        Some((
                            FloraSpecies::Rockbud,
                            0.85 + 1.3 * u64_to_f32(h5),
                            0.95 + 1.15 * u64_to_f32(splitmix64(h5)),
                        ))
                    }
                }
            };

            if let Some((species, height, radius)) = chosen {
                out.push(FloraInstance {
                    pos: Vec2::new((wx - origin.x) as f32, (wy - origin.y) as f32),
                    z,
                    height,
                    radius,
                    species,
                    yaw: u64_to_f32(splitmix64(h4 ^ 0x3C3C)) * std::f32::consts::TAU,
                    seed: (h & 0xFFFF) as u16,
                });
            }
        }
    }
}

fn scatter_ground_tier<F>(
    tier_seed: u64,
    _world_seed: u64,
    block: EmitArea,
    cell_m: f64,
    surface_query: &mut F,
    out: &mut Vec<FloraInstance>,
) where
    F: FnMut(DVec2) -> (GeoSample, f32, Ground, bool),
{
    let origin = block.origin;
    let max_xy = origin + DVec2::splat(block.size);
    let ix0 = (origin.x / cell_m).floor() as i64;
    let iy0 = (origin.y / cell_m).floor() as i64;
    let ix1 = (max_xy.x / cell_m).floor() as i64;
    let iy1 = (max_xy.y / cell_m).floor() as i64;

    for iy in iy0..=iy1 {
        for ix in ix0..=ix1 {
            let h = hash2(tier_seed, ix, iy);
            let roll = u64_to_f32(h);
            let h2 = splitmix64(h);
            let h3 = splitmix64(h2);

            let (wx, wy) = (
                (ix as f64 + 0.14 + 0.72 * u64_to_f32(h2) as f64) * cell_m,
                (iy as f64 + 0.14 + 0.72 * u64_to_f32(h3) as f64) * cell_m,
            );
            // Crop and orchard rows snap to the lattice centre, everything else keeps the jittered
            // position. The block containing the final position owns the plant.
            let xy = DVec2::new(wx, wy);
            let row = DVec2::new((ix as f64 + 0.5) * cell_m, (iy as f64 + 0.5) * cell_m);
            let (owns, owns_row) = (block.contains(xy), block.contains(row));
            if !owns && !owns_row {
                continue;
            }
            let (geo, z, ground, cleared) = surface_query(xy);

            // Scouring-blasted Aimia has zero living flora!
            if geo.biome == Biome::AimianRuins {
                continue;
            }

            // Structured LavisPolyp rows on Rosharan Farmland (NEVER on Shinovar farmland!).
            if ground == Ground::Farmland {
                if geo.biome == Biome::Shinovar {
                    continue;
                }
                if owns_row && (iy % 3) != 2 && roll < 0.88 {
                    let (row_wx, row_wy) = (row.x, row.y);
                    let (_, rz, rg, _) = surface_query(DVec2::new(row_wx, row_wy));
                    if rg == Ground::Farmland {
                        let h4 = splitmix64(h3);
                        out.push(FloraInstance {
                            pos: Vec2::new((row_wx - origin.x) as f32, (row_wy - origin.y) as f32),
                            z: rz,
                            height: 1.15 + 1.05 * u64_to_f32(h4),
                            radius: 0.60 + 0.36 * u64_to_f32(splitmix64(h4)),
                            species: FloraSpecies::LavisPolyp,
                            yaw: u64_to_f32(h2) * std::f32::consts::TAU,
                            seed: (h & 0xFFFF) as u16,
                        });
                    }
                }
                continue;
            }
            if !owns {
                continue;
            }

            let is_warm_rim = geo.geothermal > 0.14;
            if cleared
                || ground.is_water()
                || ground.is_human_surface()
                || ground == Ground::Snow
                || geo.is_water
                || (geo.chasm > 0.14 && geo.chasm < 0.72)
                || (!is_warm_rim && geo.height > 2100.0)
                || geo.height > 3750.0
                || geo.biome == Biome::Shinovar
            {
                continue;
            }

            if geo.chasm >= 0.72
                && u64_to_f32(splitmix64(h3 ^ 0xC4A5)) > chasm_floor::growth(&geo, xy)
            {
                continue;
            }
            let h4 = splitmix64(h3);
            let h5 = splitmix64(h4);
            let pick = u64_to_f32(h4);

            // Nightwatcher's Valley: dense rainforest ground-layer fern & reed carpet!
            if geo.biome == Biome::NightwatcherValley {
                if roll > 0.76 * valley::growth(xy).1 {
                    continue;
                }
                let (species, height, radius) = if pick < 0.65 {
                    (
                        FloraSpecies::Pralla,
                        0.75 + 0.95 * u64_to_f32(h5),
                        0.95 + 0.80 * u64_to_f32(splitmix64(h5)),
                    )
                } else {
                    (
                        FloraSpecies::Knobweed,
                        1.3 + 1.6 * u64_to_f32(h5),
                        0.50 + 0.38 * u64_to_f32(splitmix64(h5)),
                    )
                };
                out.push(FloraInstance {
                    pos: Vec2::new((wx - origin.x) as f32, (wy - origin.y) as f32),
                    z,
                    height,
                    radius,
                    species,
                    yaw: u64_to_f32(splitmix64(h4 ^ 0x7777)) * std::f32::consts::TAU,
                    seed: (h & 0xFFFF) as u16,
                });
                continue;
            }

            // Frostlands: dwarf 0.42× fist-sized Rockbuds clinging to leeward stones!
            if geo.biome == Biome::Frostlands {
                let shelter = (geo.leeward * 0.75 + geo.lait_shelter * 0.95).clamp(0.0, 1.0);
                if roll > 0.08 + shelter * 0.24 {
                    continue;
                }
                out.push(FloraInstance {
                    pos: Vec2::new((wx - origin.x) as f32, (wy - origin.y) as f32),
                    z,
                    height: (0.50 + 0.65 * u64_to_f32(h5)) * 0.42,
                    radius: (0.60 + 0.65 * u64_to_f32(splitmix64(h5))) * 0.42,
                    species: FloraSpecies::Rockbud,
                    yaw: u64_to_f32(splitmix64(h4 ^ 0x7777)) * std::f32::consts::TAU,
                    seed: (h & 0xFFFF) as u16,
                });
                continue;
            }

            // Emul Drunmu Basin: dense shivering-grass & pile-vine ground belt!
            let drunmu = drunmu_basin_weight(xy, &geo);
            if drunmu > 0.22 {
                if roll > 0.26 + drunmu * 0.46 {
                    continue;
                }
                let (species, height, radius) = if pick < 0.52 {
                    (
                        FloraSpecies::Pralla,
                        0.85 + 0.95 * u64_to_f32(h5),
                        0.95 + 0.75 * u64_to_f32(splitmix64(h5)),
                    )
                } else {
                    (
                        FloraSpecies::Knobweed,
                        1.8 + 2.2 * u64_to_f32(h5),
                        0.60 + 0.42 * u64_to_f32(splitmix64(h5)),
                    )
                };
                out.push(FloraInstance {
                    pos: Vec2::new((wx - origin.x) as f32, (wy - origin.y) as f32),
                    z,
                    height,
                    radius,
                    species,
                    yaw: u64_to_f32(splitmix64(h4 ^ 0x7777)) * std::f32::consts::TAU,
                    seed: (h & 0xFFFF) as u16,
                });
                continue;
            }

            let shelter = (geo.leeward * 0.72
                + geo.lait_shelter * 0.95
                + geo.wetness * 0.65
                + geo.geothermal * 0.95)
                .clamp(0.0, 1.0);
            let wind_scoured =
                geo.macro_sample.shin_w < 0.4 && geo.macro_sample.storm > 0.35 && shelter < 0.22;

            let max_roll = if is_warm_rim {
                0.66
            } else if geo.biome == Biome::VedenHighlands {
                (0.22 + shelter * 0.52).clamp(0.18, 0.72)
            } else if geo.biome == Biome::ReshiArchipelago {
                0.62
            } else if wind_scoured {
                0.085
            } else {
                (0.12 + shelter * 0.46).clamp(0.10, 0.56)
            };
            if roll > max_roll {
                continue;
            }

            let (species, height, radius) = if wind_scoured {
                // Tight, low, storm-hardened Rockbuds clinging to exposed eastern ridges.
                let s = if geo.biome == Biome::StormBarrens {
                    0.50
                } else {
                    1.0
                };
                (
                    FloraSpecies::Rockbud,
                    (0.38 + 0.42 * u64_to_f32(h5)) * s,
                    (0.50 + 0.48 * u64_to_f32(splitmix64(h5))) * s,
                )
            } else if (geo.wetness > 0.45 || geo.chasm >= 0.72) && pick < 0.46 {
                (
                    FloraSpecies::Knobweed,
                    1.2 + 1.6 * u64_to_f32(h5),
                    0.45 + 0.35 * u64_to_f32(splitmix64(h5)),
                )
            } else if (shelter > 0.30 || is_warm_rim || geo.biome == Biome::VedenHighlands)
                && pick
                    < if geo.biome == Biome::VedenHighlands {
                        0.64
                    } else {
                        0.44
                    }
            {
                (
                    FloraSpecies::Pralla,
                    0.65 + 0.95 * u64_to_f32(h5),
                    0.85 + 0.75 * u64_to_f32(splitmix64(h5)),
                )
            } else {
                (
                    FloraSpecies::Rockbud,
                    0.55 + 0.95 * u64_to_f32(h5),
                    0.65 + 0.85 * u64_to_f32(splitmix64(h5)),
                )
            };

            out.push(FloraInstance {
                pos: Vec2::new((wx - origin.x) as f32, (wy - origin.y) as f32),
                z,
                height,
                radius,
                species,
                yaw: u64_to_f32(splitmix64(h4 ^ 0x7777)) * std::f32::consts::TAU,
                seed: (h & 0xFFFF) as u16,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geology::MacroSample;

    fn mock_geo(
        biome: Biome,
        nation_id: u16,
        height: f32,
        ground: Ground,
        is_water: bool,
    ) -> GeoSample {
        GeoSample {
            height,
            ground,
            biome,
            nation_id,
            slope: 0.0,
            shore_m: if is_water { -2.0 } else { 5_000.0 },
            chasm: 0.0,
            lait_shelter: 0.45,
            leeward: 0.55,
            geothermal: 0.0,
            floodplain: 0.0,
            wetness: 0.40,
            shore_sdf_m: if is_water { 2.0 } else { -16.0 },
            water_flow: 0.0,
            micro: 0.0,
            is_water,
            tone: Default::default(),
            vegetation: Biome::ALL.map(|b| (b == biome) as u8 as f32),
            macro_sample: MacroSample {
                macro_h: height,
                biome,
                nation_id,
                pop: 0.3,
                storm: 0.65,
                people: 0.3,
                shin_w: if biome == Biome::Shinovar { 1.0 } else { 0.0 },
                purelake_w: if biome == Biome::Purelake { 0.62 } else { 0.0 },
                ocean_w: if is_water { 0.8 } else { 0.0 },
            },
        }
    }

    fn dummy_world() -> WorldPack {
        WorldPack {
            seed: 42_1337,
            nations: Vec::new(),
            regions: Vec::new(),
            settlements: Vec::new(),
            roads: Vec::new(),
            streets: Vec::new(),
            rivers: Vec::new(),
            spots: Vec::new(),
            landmarks: Vec::new(),
            terrain: Default::default(),
            cities: Vec::new(),
            warcamps: Vec::new(),
            lore: Default::default(),
            scenes: Vec::new(),
            scene: None,
            era: Default::default(),
            derived: Default::default(),
        }
    }

    fn scatter_flora(
        world: &WorldPack,
        block: EmitArea,
        mut query: impl FnMut(DVec2) -> (GeoSample, f32, Ground, bool),
    ) -> Vec<FloraInstance> {
        let mut out = Vec::new();
        scatter_trees(world, block, &mut query, &mut out);
        scatter_undergrowth(world, block, &mut query, &mut out);
        out
    }
    fn block_at(p: DVec2) -> EmitArea {
        EmitArea {
            origin: (p / FLORA_BLOCK_M).floor() * FLORA_BLOCK_M,
            size: FLORA_BLOCK_M,
            lod: 14,
        }
    }

    #[test]
    fn regional_ecosystems_match_canonical_lore() {
        let world = dummy_world();
        let node = block_at(DVec2::new(256_000.0, 192_000.0));

        // 1. Shinovar Farmland: ZERO alien LavisPolyp; spawns ShinOak orchards & Shalebark hedgerows!
        let shin_farm = scatter_flora(&world, node, |_xy| {
            let g = mock_geo(Biome::Shinovar, 17, 120.0, Ground::Farmland, false);
            (g, 120.0, Ground::Farmland, false)
        });
        assert!(
            !shin_farm
                .iter()
                .any(|f| f.species == FloraSpecies::LavisPolyp),
            "Shinovar Farmland must NEVER spawn alien LavisPolyp!"
        );
        assert!(
            shin_farm.iter().any(|f| f.species == FloraSpecies::ShinOak),
            "Shinovar Farmland must spawn ShinOak fruit orchards"
        );

        // 2. Nightwatcher's Valley: closed canopy (>= 205), dense tall trees + Pralla understory!
        let nw_geo = mock_geo(
            Biome::NightwatcherValley,
            15,
            410.0,
            Ground::ShinGrass,
            false,
        );
        let woods = valley::CENTER + DVec2::new(500.0, 300.0);
        let nw_can = compute_canopy(world.seed, woods, &nw_geo, Ground::ShinGrass, false, 0.5);
        assert!(
            nw_can >= 205,
            "Nightwatcher Valley canopy must be closed (>= 205), got {nw_can}"
        );
        let nw_flora = scatter_flora(&world, block_at(woods), |_xy| {
            (nw_geo, 410.0, Ground::ShinGrass, false)
        });
        assert!(
            nw_flora
                .iter()
                .any(|f| f.species == FloraSpecies::ShinOak && f.height >= 14.0)
        );
        assert!(nw_flora.iter().any(|f| f.species == FloraSpecies::Pralla));

        // 3. Aimia: Scouring-blasted dead wasteland — ZERO living flora and canopy == 0!
        let aimia_geo = mock_geo(Biome::AimianRuins, 21, 80.0, Ground::Cremstone, false);
        assert_eq!(
            compute_canopy(
                world.seed,
                DVec2::new(419_060.0, 1_496_828.0),
                &aimia_geo,
                Ground::Cremstone,
                false,
                0.5
            ),
            0
        );
        let aimia_flora = scatter_flora(&world, node, |_xy| {
            (aimia_geo, 80.0, Ground::Cremstone, false)
        });
        assert!(
            aimia_flora.is_empty(),
            "Aimia must have ZERO living flora, got {}",
            aimia_flora.len()
        );

        // 4. Frostlands: NO tall trees, dwarf fist-sized Rockbuds (<= 0.65 m)!
        let frost_geo = mock_geo(Biome::Frostlands, 4, 180.0, Ground::HighlandRock, false);
        let frost_flora = scatter_flora(&world, node, |_xy| {
            (frost_geo, 180.0, Ground::HighlandRock, false)
        });
        assert!(
            !frost_flora.iter().any(|f| matches!(
                f.species,
                FloraSpecies::StormTree | FloraSpecies::ShinOak | FloraSpecies::ShinPine
            )),
            "Frostlands must have NO tall trees"
        );
        let max_rockbud = frost_flora
            .iter()
            .filter(|f| f.species == FloraSpecies::Rockbud)
            .map(|f| f.height)
            .fold(0.0f32, f32::max);
        assert!(
            max_rockbud > 0.0 && max_rockbud <= 0.65,
            "Frostlands Rockbuds must be dwarf fist-sized, got max {max_rockbud}"
        );

        // 5. Jah Keved (`VedenHighlands`) canopy strictly lusher than Alethkar (`AlethiHeartland`).
        let veden_geo = mock_geo(Biome::VedenHighlands, 5, 220.0, Ground::Shale, false);
        let aleth_geo = mock_geo(Biome::AlethiHeartland, 1, 220.0, Ground::Shale, false);
        let p = DVec2::new(3_400_000.0, 1_300_000.0);
        assert!(
            compute_canopy(world.seed, p, &veden_geo, Ground::Shale, false, 0.5)
                > compute_canopy(world.seed, p, &aleth_geo, Ground::Shale, false, 0.5),
            "Jah Keved canopy must exceed Alethkar canopy"
        );

        // 6. No trees stand in the open water around the Reshi islands.
        let shoal = mock_geo(Biome::ReshiArchipelago, 20, -1.8, Ground::Ocean, true);
        let in_water = scatter_flora(&world, node, |_xy| (shoal, -1.8, Ground::Ocean, false));
        assert!(!in_water.iter().any(|f| f.height > 3.0));

        // 7. Emul Drunmu Basin: towering Knobweed pile-vines (>= 3.0 m) & Pralla!
        let drunmu_node = block_at(DRUNMU_BASIN_CENTER);
        let drunmu_geo = mock_geo(Biome::MakabakSteppe, 15, 190.0, Ground::SteppeSoil, false);
        let drunmu_flora = scatter_flora(&world, drunmu_node, |_xy| {
            (drunmu_geo, 190.0, Ground::SteppeSoil, false)
        });
        assert!(
            drunmu_flora
                .iter()
                .any(|f| f.species == FloraSpecies::Knobweed && f.height >= 3.0),
            "Emul Drunmu Basin must spawn towering >= 3 m Knobweed pile-vines!"
        );

        // 8. Purelake open water: ZERO floating horizon trees!
        let mut pure_open = mock_geo(Biome::Purelake, 10, 0.25, Ground::PurelakeWater, true);
        pure_open.shore_sdf_m = 10.0;
        let pure_flora = scatter_flora(&world, node, |_xy| {
            (pure_open, 0.25, Ground::PurelakeWater, false)
        });
        assert!(
            pure_flora.is_empty(),
            "Open Purelake water must spawn ZERO floating trees/reeds, got {}",
            pure_flora.len()
        );
    }
}
