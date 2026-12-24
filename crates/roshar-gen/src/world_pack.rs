//! Stage 1 -> Stage 2 compilation: builds the master `WorldPack` (`240` LOD 0
//! regions + canonical settlements, roads, rivers, spots, and macro landmarks)
//! from `roshar_lore::WorldSource`.

use glam::DVec2;
use rayon::prelude::*;
use roshar_lore::{WorldSource, macro_ground};
use roshar_pack::{
    Biome, Flatten, FlattenHeight, Ground, LOD0_COVER_SIDE, LOD0_QUADS, LOD0_VERTS, NationMeta,
    NodeId, REGION_COLS, REGION_COUNT, REGION_ROWS, REGION_SIZE_M, RegionLod0, RiverSpline,
    RoadSpline, Settlement, SpotOverride, TerrainPack, WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack,
};

use crate::base_terrain::{BASE_SPACING_M, Coast, Surface, encode, solve};
use crate::hydrology::{PURELAKE_WATER_Z, rivers_from_base};
use crate::land::Land;
use crate::noise::{fbm2, grad_noise2, point_segment_dist_sq, smoothstep};
use crate::roads::route_roads;

/// Precomputed axis-aligned bounding box for fast polyline culling during LOD 0 build.
struct BBox {
    min: DVec2,
    max: DVec2,
}

impl BBox {
    fn from_points(pts: &[DVec2], pad: f64) -> Self {
        let mut min = DVec2::splat(f64::MAX);
        let mut max = DVec2::splat(f64::MIN);
        for &p in pts {
            min = min.min(p);
            max = max.max(p);
        }
        Self {
            min: min - DVec2::splat(pad),
            max: max + DVec2::splat(pad),
        }
    }
}

/// What the macro grids need to know about one place.
#[derive(Clone, Copy)]
struct Place {
    elevation: f32,
    is_land: bool,
    is_purelake: bool,
    /// `0..1` ruggedness.
    rugged: f32,
    slope: f32,
    /// Highstorm strength on land.
    storm: Option<f32>,
}

/// Ground of the base terrain, averaged over `size` metres.
fn solved_place(land: &Land, xy: DVec2, size: f64) -> Place {
    let s = land
        .sample(xy, size as f32)
        .expect("the base terrain has been solved");
    let dry = s.shore_m > 0.0;
    let is_purelake = !dry && s.water == Surface::Purelake;
    Place {
        elevation: if dry {
            land.mean_height(xy, size)
        } else if is_purelake {
            PURELAKE_WATER_Z
        } else {
            s.terrain.height
        },
        is_land: dry,
        is_purelake,
        rugged: s.terrain.alpine,
        slope: s.terrain.slope,
        storm: dry.then_some(s.terrain.storm),
    }
}

/// Build the master `WorldPack` from a `WorldSource`.
pub fn build_world_pack(source: &WorldSource) -> WorldPack {
    build_world_pack_at(source, BASE_SPACING_M)
}

/// `build_world_pack` with the base terrain solved at `spacing_m`; coarser is faster.
pub fn build_world_pack_at(source: &WorldSource, spacing_m: f64) -> WorldPack {
    // 1. The base terrain, from the coast, ranges and rivers traced from the map.
    let map = solve(&source.terrain, spacing_m, |g| {
        Coast::traced(&source.terrain, g)
    });
    let shattered = &source.terrain.shattered;
    let terrain = TerrainPack {
        base: encode(&map),
        plains: source
            .terrain
            .plains
            .iter()
            .map(|p| (p.center, p.radius_km))
            .collect(),
        shattered_center: shattered.center,
        shattered_radius_km: shattered.radius_km,
        shattered_elevation_m: shattered.elevation_m,
        shattered_relief_m: shattered.relief_m,
    };

    // 2. Everything else is read back from the packed base, exactly as it will be at runtime.
    let land = Land::new(&WorldPack {
        terrain: terrain.clone(),
        ..pack_without_ground(source, Vec::new())
    })
    .expect("a freshly encoded base decodes");
    let rivers = rivers_from_base(land.base().expect("base just encoded"), source);
    let roads = route_roads(&land, &source.roads);
    let mut regions = build_regions(source, &roads, &rivers, |p, size| {
        solved_place(&land, p, size)
    });
    // Culling needs the true extent of the peaks, not that of the averaged grid.
    for r in &mut regions {
        let (lo, hi) = land.height_range(r.id.origin_m(), REGION_SIZE_M);
        (r.min_z, r.max_z) = (r.min_z.min(lo), r.max_z.max(hi));
    }
    // Islands smaller than a macro cell belong to the nation of the town on them.
    for s in &source.settlements {
        let nation = source.nations.iter().find(|n| n.id == s.region_id);
        let Some(biome) = nation
            .map(|n| n.primary_biome)
            .filter(|b| *b != Biome::Ocean)
        else {
            continue;
        };
        let (r, c) = (s.pos / REGION_SIZE_M, LOD0_COVER_SIDE as usize);
        let region = &mut regions[r.y as usize * REGION_COLS as usize + r.x as usize];
        let at = (r.fract() * LOD0_COVER_SIDE as f64).as_uvec2();
        let cell = &mut region.biomes[at.y as usize * c + at.x as usize];
        if *cell == Biome::Ocean {
            *cell = biome;
        }
    }
    let mut world = WorldPack {
        terrain,
        rivers,
        roads,
        ..pack_without_ground(source, regions)
    };

    // Towns without a plan of their own get one; what was derived from the world knows nothing of them.
    let towns = crate::town_plan::town_plans(&world);
    world.cities.extend(towns);
    world.derived = Default::default();

    // 3. Authored levels and landmarks stand on the finished ground.
    let level = |sp: &SpotOverride| -> Vec<f32> {
        let level = |f: &Flatten| match f.height {
            FlattenHeight::Absolute(z) => z,
            FlattenHeight::Ground(dz) => {
                let p = sp.center + f.center.as_dvec2();
                crate::geology::geo_sample(&world, p).height + dz
            }
        };
        sp.flatten.iter().map(level).collect()
    };
    let levels: Vec<_> = world.spots.iter().map(level).collect();
    let in_scenes: Vec<_> = world.scenes.iter().map(|s| level(&s.place)).collect();
    let spots = world.spots.iter_mut().zip(levels);
    let scenes = (world.scenes.iter_mut().map(|s| &mut s.place)).zip(in_scenes);
    for (sp, levels) in spots.chain(scenes) {
        for (f, z) in sp.flatten.iter_mut().zip(levels) {
            f.level_m = z;
        }
    }
    let grounds: Vec<f64> = (world.landmarks.iter())
        .map(|l| crate::sample_height(&world, l.pos.truncate()) as f64)
        .collect();
    for (l, ground) in world.landmarks.iter_mut().zip(grounds) {
        if l.pos.z <= 0.0 {
            l.pos.z += ground;
        }
        if l.name.starts_with("Urithiru") {
            l.solids = crate::tower::masses();
        }
    }
    // 4. Now that everything stands.
    world.streets = crate::streets::find(&world);
    world
}

fn pack_without_ground(source: &WorldSource, regions: Vec<RegionLod0>) -> WorldPack {
    WorldPack {
        seed: source.seed,
        nations: source.nations.clone(),
        regions,
        settlements: source.settlements.clone(),
        roads: source.roads.clone(),
        streets: Vec::new(),
        rivers: Vec::new(),
        spots: source.spots.clone(),
        landmarks: source.landmarks.clone(),
        cities: source.cities.clone(),
        warcamps: source.warcamps.clone(),
        lore: source.lore.clone(),
        scenes: source.scenes.clone(),
        scene: None,
        era: Default::default(),
        terrain: TerrainPack::default(),
        derived: Default::default(),
    }
}

/// Compile the 240 LOD 0 regions from the ground reported by `place(position, size)`.
fn build_regions(
    source: &WorldSource,
    roads: &[RoadSpline],
    rivers: &[RiverSpline],
    place: impl Fn(DVec2, f64) -> Place + Sync,
) -> Vec<RegionLod0> {
    let gw = (REGION_COLS * LOD0_QUADS + 1) as usize;
    let gh = (REGION_ROWS * LOD0_QUADS + 1) as usize;
    let v_step = REGION_SIZE_M / LOD0_QUADS as f64;

    // One seamless global vertex grid, so regions share bit-identical edges.
    let global_heights: Vec<f32> = (0..gw * gh)
        .into_par_iter()
        .map(|i| {
            let p = DVec2::new((i % gw) as f64, (i / gw) as f64) * v_step;
            place(
                p.min(DVec2::new(WORLD_WIDTH_M, WORLD_HEIGHT_M)),
                v_step * 0.5,
            )
            .elevation
        })
        .collect();

    // Roads only draw people from tens of kilometres around: every eighth bend is enough.
    let roads: Vec<RoadSpline> = roads
        .iter()
        .map(|r| {
            let mut points: Vec<DVec2> = r.points.iter().copied().step_by(8).collect();
            points.extend(r.points.last());
            RoadSpline {
                points,
                ..r.clone()
            }
        })
        .collect();
    let road_boxes: Vec<BBox> = roads
        .iter()
        .map(|r| BBox::from_points(&r.points, 55_000.0))
        .collect();
    let river_boxes: Vec<BBox> = rivers
        .iter()
        .map(|r| BBox::from_points(&r.points, 35_000.0))
        .collect();

    // Nation lookup by id (fallback to index if ids match).
    let max_nation_id = source.nations.iter().map(|n| n.id).max().unwrap_or(0) as usize;
    let mut nation_by_id: Vec<Option<&NationMeta>> = vec![None; max_nation_id + 1];
    for n in &source.nations {
        nation_by_id[n.id as usize] = Some(n);
    }

    let ocean_nation_id = source
        .nations
        .iter()
        .find(|n| n.primary_biome == Biome::Ocean)
        .map(|n| n.id)
        .unwrap_or(0);

    (0..REGION_COUNT)
        .into_par_iter()
        .map(|idx| {
            let rx = (idx as u32) % REGION_COLS;
            let ry = (idx as u32) / REGION_COLS;
            build_single_region(
                source,
                &roads,
                rivers,
                rx,
                ry,
                gw,
                &global_heights,
                &place,
                &nation_by_id,
                ocean_nation_id,
                &road_boxes,
                &river_boxes,
            )
        })
        .collect()
}

/// Organic domain warp for nation/biome borders at 50..300 km wavelengths.
///
/// Landscapes that cross borders are a weighted Voronoi, so raw borders are straight or circular arcs. Only the
/// territory lookup is warped: land, elevation, Purelake and the Valley come from the traced map
/// and stay put. The warp vanishes around every settlement, authored spot and landmark.
fn border_warped_xy(source: &WorldSource, xy: DVec2) -> DVec2 {
    const OCTAVES: [(f64, f64); 4] = [
        (280_000.0, 58_000.0),
        (125_000.0, 34_000.0),
        (56_000.0, 18_000.0),
        (30_000.0, 7_000.0),
    ];
    let anchors = (source.settlements.iter().map(|s| s.pos))
        .chain(source.spots.iter().map(|s| s.center))
        .chain(source.landmarks.iter().map(|l| l.pos.truncate()));
    let nearest = anchors
        .map(|p| p.distance(xy))
        .fold(f64::INFINITY, f64::min);
    let free = smoothstep(16_000.0, 95_000.0, nearest as f32) as f64;
    let mut warp = DVec2::ZERO;
    for (i, (wavelength, amp)) in OCTAVES.into_iter().enumerate() {
        let seed = source.seed ^ (0xB0D_E400 + i as u64 * 2);
        let p = xy / wavelength;
        warp += amp * DVec2::new(grad_noise2(seed, p) as f64, grad_noise2(seed + 1, p) as f64);
    }
    xy + warp * free
}

#[allow(clippy::too_many_arguments)]
fn build_single_region(
    source: &WorldSource,
    roads: &[RoadSpline],
    rivers: &[RiverSpline],
    rx: u32,
    ry: u32,
    gw: usize,
    global_heights: &[f32],
    place: &(impl Fn(DVec2, f64) -> Place + Sync),
    nation_by_id: &[Option<&NationMeta>],
    ocean_nation_id: u16,
    road_boxes: &[BBox],
    river_boxes: &[BBox],
) -> RegionLod0 {
    let mut heights = Vec::with_capacity(LOD0_VERTS * LOD0_VERTS);
    let mut min_z = f32::MAX;
    let mut max_z = f32::MIN;

    let gx0 = (rx * LOD0_QUADS) as usize;
    let gy0 = (ry * LOD0_QUADS) as usize;
    for vy in 0..LOD0_VERTS {
        let row_off = (gy0 + vy) * gw + gx0;
        for vx in 0..LOD0_VERTS {
            let h = global_heights[row_off + vx];
            min_z = min_z.min(h);
            max_z = max_z.max(h);
            heights.push(h);
        }
    }

    let side = LOD0_COVER_SIDE as usize;
    let cell_count = side * side;
    let mut cover = Vec::with_capacity(cell_count);
    let mut biomes = Vec::with_capacity(cell_count);
    let mut population = Vec::with_capacity(cell_count);
    let mut storm_exposure = Vec::with_capacity(cell_count);

    let region_origin = DVec2::new(rx as f64 * REGION_SIZE_M, ry as f64 * REGION_SIZE_M);
    let cell_size = REGION_SIZE_M / LOD0_COVER_SIDE as f64;

    // Pre-filter settlements/roads/rivers relevant to this region (+ generous halo).
    let r_min = region_origin - DVec2::splat(160_000.0);
    let r_max = region_origin + DVec2::splat(REGION_SIZE_M + 160_000.0);

    let local_settlements: Vec<&Settlement> = source
        .settlements
        .iter()
        .filter(|s| {
            s.pos.x >= r_min.x && s.pos.x <= r_max.x && s.pos.y >= r_min.y && s.pos.y <= r_max.y
        })
        .collect();

    let local_roads: Vec<&RoadSpline> = roads
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            let b = &road_boxes[*i];
            b.max.x >= region_origin.x
                && b.min.x <= region_origin.x + REGION_SIZE_M
                && b.max.y >= region_origin.y
                && b.min.y <= region_origin.y + REGION_SIZE_M
        })
        .map(|(_, r)| r)
        .collect();

    let local_rivers: Vec<&RiverSpline> = rivers
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            let b = &river_boxes[*i];
            b.max.x >= region_origin.x
                && b.min.x <= region_origin.x + REGION_SIZE_M
                && b.max.y >= region_origin.y
                && b.min.y <= region_origin.y + REGION_SIZE_M
        })
        .map(|(_, r)| r)
        .collect();

    // Histograms for dominant nation and biome.
    let mut biome_counts = [0u32; Biome::COUNT];
    let mut land_nation_counts: Vec<(u16, u32)> = Vec::new();
    let mut land_cells = 0u32;

    let territory_at = |xy: DVec2, near: DVec2| -> (u16, Biome) {
        let nid = source.territories.zone(&source.nations, xy, near);
        let meta = nation_by_id.get(nid as usize).and_then(|o| *o);
        let b = meta
            .map(|m| m.primary_biome)
            .unwrap_or(Biome::AlethiHeartland);
        let owner = || {
            let id = source.territories.owner(xy)?;
            source.nations.iter().find(|n| n.id == id)
        };
        if b == Biome::MistedMountains
            && let Some(o) = owner().filter(|o| o.primary_biome == Biome::MakabakSteppe)
            && crate::geology::misted_west_slope(xy).0 > 0.3
        {
            // Below the mountains in the south lies Alm, not Shinovar.
            return (o.id, o.primary_biome);
        }
        if !matches!(b, Biome::Ocean | Biome::Purelake) {
            return (nid, b);
        }
        // Dry land pixel whose nearest Voronoi nation happened to be Ocean or Purelake
        // (e.g. narrow Marabethia northern shore separating Purelake from the Reshi Sea):
        // fall back to nearest true land nation so dry land is NEVER flooded into Purelake!
        match owner().or_else(|| nearest_land_nation(&source.nations, near)) {
            Some(alt) => (alt.id, alt.primary_biome),
            None => (nid, Biome::StormCoast),
        }
    };

    for cy in 0..side {
        let wy = region_origin.y + (cy as f64 + 0.5) * cell_size;
        for cx in 0..side {
            let wx = region_origin.x + (cx as f64 + 0.5) * cell_size;
            let xy = DVec2::new(wx, wy);

            let here = place(xy, cell_size);
            let (elev, is_land, is_purelake) = (here.elevation, here.is_land, here.is_purelake);

            // Owning nation & biome.
            let is_nightwatcher_valley =
                is_land && source.nations.len() >= 10 && crate::geology::in_nightwatcher_valley(xy);

            let (nid, biome) = if is_purelake {
                let nid = source
                    .nations
                    .iter()
                    .find(|n| n.primary_biome == Biome::Purelake)
                    .map(|n| n.id)
                    .unwrap_or_else(|| source.nation_at(xy));
                (nid, Biome::Purelake)
            } else if !is_land {
                (ocean_nation_id, Biome::Ocean)
            } else if is_nightwatcher_valley {
                // Canonical "The Valley" (Nightwatcher's Forest): oriented mountain hollow south
                // of Tower Mountains / Urithiru; keeps `source.nations.len() == 22` intact!
                (source.nation_at(xy), Biome::NightwatcherValley)
            } else {
                territory_at(xy, border_warped_xy(source, xy))
            };

            if is_land || is_purelake {
                land_cells += 1;
                biome_counts[biome as usize] += 1;
                // The region's owner is a majority vote over the unwarped territories, so the
                // organic border warp never hands a settlement to a neighbouring nation.
                let owner = if is_purelake || is_nightwatcher_valley {
                    nid
                } else {
                    territory_at(xy, xy).0
                };
                if let Some(entry) = land_nation_counts.iter_mut().find(|(id, _)| *id == owner) {
                    entry.1 += 1;
                } else {
                    land_nation_counts.push((owner, 1));
                }
            }

            // Population density (people/km^2 equivalent, then log-encoded to 0..255).
            let pop_u8 = if (!is_land && !is_purelake)
                || biome == Biome::NightwatcherValley
                || biome == Biome::AimianRuins
            {
                0
            } else {
                let base_pop = nation_by_id
                    .get(nid as usize)
                    .and_then(|o| *o)
                    .map(|m| m.pop_density)
                    .unwrap_or(4.0);

                // Organic rural clustering variation.
                let rural_n = 0.75
                    + 0.50
                        * fbm2(
                            source.seed ^ 0x41C6_4E6D,
                            xy * (1.0 / 95_000.0),
                            3,
                            2.0,
                            0.5,
                        );
                let mut density = if is_purelake {
                    (base_pop * 0.35 * rural_n.max(0.2)).max(0.5)
                } else {
                    // Penalize extreme alpine summits while keeping valleys populated.
                    let elev_factor = 1.0 - smoothstep(1400.0, 3400.0, elev) * 0.88;
                    let mtn_factor = 1.0 - 0.55 * here.rugged;
                    (base_pop * rural_n.max(0.15) * elev_factor * mtn_factor).max(0.1)
                };

                // Gaussian peaks around canonical settlements.
                for s in &local_settlements {
                    let dist = xy.distance(s.pos) as f32;
                    let sigma = (s.kind.radius_m() * 6.5).clamp(10_000.0, 68_000.0);
                    if dist < sigma * 3.0 {
                        let g = (-0.5 * (dist / sigma) * (dist / sigma)).exp();
                        let peak = (s.population as f32).sqrt() * 0.55;
                        density += peak * g;
                    }
                }

                // Trade road & river corridor population boost.
                if is_land {
                    let road_d = min_dist_to_roads(xy, &local_roads);
                    if road_d < 35_000.0 {
                        let f = 1.0 - smoothstep(0.0, 35_000.0, road_d);
                        density += (10.0 + base_pop * 0.35) * f;
                    }
                    let riv_d = min_dist_to_rivers(xy, &local_rivers);
                    if riv_d < 22_000.0 {
                        let f = 1.0 - smoothstep(0.0, 22_000.0, riv_d);
                        density += (8.0 + base_pop * 0.25) * f;
                    }
                }

                // Log-encode into 0..255 so sparse Frostlands (~0.5) and dense capitals (~250+)
                // both have clean dynamic range.
                let norm = ((1.0 + density).ln() / (1.0 + 220.0_f32).ln()).clamp(0.0, 1.0);
                (norm * 255.0).round() as u8
            };

            // Storm exposure: what the base terrain lets through, steered by the nation's climate.
            let east_t = (wx / WORLD_WIDTH_M) as f32;
            let base_grad = (0.18 + 0.82 * east_t.powf(0.85)).clamp(0.0, 1.0);
            let arriving = here.storm.unwrap_or(base_grad);
            let misted_west = if biome == Biome::MistedMountains {
                crate::geology::misted_west_slope(xy).0
            } else {
                0.0
            };
            let nation_storm = if biome == Biome::MistedMountains {
                // Crest-signed Misted Mountains rain-shadow: eastern storm-catching slopes (~0.58)
                // drop sharply across the spine to sheltered western Shinovar foothills (~0.08).
                0.58 * (1.0 - misted_west) + 0.08 * misted_west
            } else {
                nation_by_id
                    .get(nid as usize)
                    .and_then(|o| *o)
                    .map(|m| m.storm_exposure)
                    .unwrap_or(base_grad)
            };
            let mut storm = if biome == Biome::NightwatcherValley {
                0.06
            } else if biome == Biome::MistedMountains {
                let raw = arriving * 0.30 + nation_storm * 0.70;
                // Keep eastern flank storm-lashed and western slope cleanly sheltered.
                raw * (1.0 - misted_west * 0.65) + 0.08 * (misted_west * 0.65)
            } else {
                arriving * 0.55 + nation_storm * 0.45
            };
            if biome == Biome::Shinovar {
                storm = storm.min(0.14);
            } else if biome == Biome::ShatteredPlains || biome == Biome::StormBarrens {
                storm = storm.max(0.82);
            }
            let storm_u8 = (storm.clamp(0.0, 1.0) * 255.0).round() as u8;

            // Ground cover for LOD 0 macro view.
            let mut g = macro_ground(elev, biome, is_purelake);
            if is_land {
                let snow_line = match biome {
                    Biome::Frostlands => 620.0,
                    Biome::MistedMountains => 2050.0 - 200.0 * misted_west,
                    Biome::TowerMountains => 1950.0,
                    Biome::HorneaterPeaks => 2350.0,
                    Biome::StormCoast if nid == 9 => 1150.0,
                    _ => 2250.0,
                };
                if elev > snow_line {
                    g = Ground::Snow;
                } else if biome == Biome::Frostlands && elev > 65.0 {
                    let snow =
                        crate::geology::frost_snow_cover(source.seed, xy, elev, cell_size as f32);
                    g = if snow {
                        Ground::Snow
                    } else {
                        Ground::HighlandRock
                    };
                } else if here.slope > 0.24 && biome != Biome::Shinovar {
                    g = if biome == Biome::HorneaterPeaks {
                        Ground::VolcanicRock
                    } else {
                        Ground::HighlandRock
                    };
                } else if pop_u8 >= 206
                    && elev < 850.0
                    && here.slope < 0.05
                    && !matches!(
                        biome,
                        Biome::Shinovar
                            | Biome::NightwatcherValley
                            | Biome::ShatteredPlains
                            | Biome::StormBarrens
                            | Biome::Frostlands
                            | Biome::HorneaterPeaks
                            | Biome::TowerMountains
                            | Biome::MistedMountains
                            | Biome::AimianRuins
                    )
                {
                    // Dense river-valley & city-halo agricultural heartlands!
                    g = Ground::Farmland;
                } else if biome == Biome::NightwatcherValley {
                    g = Ground::ShinGrass;
                } else if biome == Biome::VedenHighlands {
                    g = if elev > 420.0 {
                        Ground::Shale
                    } else {
                        Ground::Cremstone
                    };
                } else if biome == Biome::ShatteredPlains {
                    g = Ground::Cremstone;
                } else if biome == Biome::AimianRuins {
                    g = if elev > 90.0 {
                        Ground::Shale
                    } else {
                        Ground::Cremstone
                    };
                } else if biome == Biome::MistedMountains {
                    if misted_west > 0.55 {
                        // Sheltered western foothills descending into Shinovar: lush green below treeline!
                        g = if elev > 1550.0 {
                            Ground::HighlandRock
                        } else {
                            Ground::ShinGrass
                        };
                    } else {
                        // Storm-catching eastern crem wall: cremstone & bare highland rock.
                        g = if elev > 1100.0 {
                            Ground::HighlandRock
                        } else if elev > 520.0 {
                            Ground::Shale
                        } else {
                            Ground::Cremstone
                        };
                    }
                } else if biome == Biome::TowerMountains {
                    g = if elev > 1100.0 {
                        Ground::HighlandRock
                    } else {
                        Ground::Shale
                    };
                }

                // Urithiru radial warmth corona applied LAST so high alpine elevation never
                // overwrites Urithiru's bare dark stone & snowmelt ring with white snow!
                if source.nations.len() >= 10 {
                    let d_uri = xy.distance(DVec2::new(2_420_736.0, 1_257_472.0)) as f32;
                    if d_uri < 1_850.0 {
                        g = if d_uri < 1_150.0 {
                            Ground::HighlandRock
                        } else {
                            Ground::Shale
                        };
                    }
                }
            }

            cover.push(g);
            biomes.push(biome);
            population.push(pop_u8);
            storm_exposure.push(storm_u8);
        }
    }

    // Dominant nation & biome for the region.
    let (nation_id, dominant_biome) = if land_cells >= (cell_count as u32 / 14).max(1) {
        let best_nation = land_nation_counts
            .into_iter()
            .max_by_key(|&(_, c)| c)
            .map(|(id, _)| id)
            .unwrap_or(ocean_nation_id);
        let best_biome = biome_counts
            .iter()
            .enumerate()
            .skip(1) // skip Ocean when land exists
            .max_by_key(|&(_, &c)| c)
            .and_then(|(i, &c)| if c > 0 { Biome::from_u8(i as u8) } else { None })
            .unwrap_or(Biome::Ocean);
        (best_nation, best_biome)
    } else {
        (ocean_nation_id, Biome::Ocean)
    };

    RegionLod0 {
        id: NodeId::new(0, rx, ry),
        nation_id,
        dominant_biome,
        heights,
        cover,
        biomes,
        population,
        storm_exposure,
        min_z,
        max_z,
    }
}

fn nearest_land_nation(nations: &[NationMeta], xy: DVec2) -> Option<&NationMeta> {
    nations
        .iter()
        .filter(|n| !matches!(n.primary_biome, Biome::Ocean | Biome::Purelake))
        .min_by(|a, b| {
            let da = a.center.distance_squared(xy);
            let db = b.center.distance_squared(xy);
            da.total_cmp(&db)
        })
}

fn min_dist_to_roads(p: DVec2, roads: &[&RoadSpline]) -> f32 {
    let mut best_d2 = f64::MAX;
    for r in roads {
        for w in r.points.windows(2) {
            let (d2, _) = point_segment_dist_sq(p, w[0], w[1]);
            if d2 < best_d2 {
                best_d2 = d2;
            }
        }
    }
    best_d2.sqrt() as f32
}

fn min_dist_to_rivers(p: DVec2, rivers: &[&RiverSpline]) -> f32 {
    let mut best_d2 = f64::MAX;
    for r in rivers {
        for w in r.points.windows(2) {
            let (d2, _) = point_segment_dist_sq(p, w[0], w[1]);
            if d2 < best_d2 {
                best_d2 = d2;
            }
        }
    }
    best_d2.sqrt() as f32
}
