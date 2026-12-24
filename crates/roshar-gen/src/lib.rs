//! Layered procedural world generation for Roshar, built in stages:
//!
//! 1. **Geological layer** (`geology`): the solved `base_terrain` of the `WorldPack` (coast,
//!    lakes, elevation, rivers, chasms) with band-limited micro relief and hero landforms.
//! 2. **Biological layer** (`biology`): storm-exposure & biome-driven canopy shading
//!    at all LODs plus deterministic Roshar flora (rockbuds, shalebark, knobweed,
//!    pralla, lavis polyps, storm trees, and multi-height Shinovar oak/pine stands).
//! 3. **Human habitation & modification layer** (`habitation`): driven by population
//!    density, roads, canonical settlements, procedural wilderness villages/huts with
//!    organic warped yards, and authored `SpotOverride`s — clears/fells flora,
//!    paints cobble/road/farmland cover, and seats culturally accurate architecture on
//!    foundations. Only authored `flatten` entries level ground.
//!
//! `generate_zone` produces terrain tiles only. Buildings, boulders and plants come from
//! `generate_object_cell` on a separate fixed grid (`objects`).

mod akinah_ground;
pub mod base_terrain;
mod beyond;
mod biology;
mod bridges;
mod chasm_floor;
mod city;
pub mod cover;
mod crypts_ground;
mod geology;
mod habitation;
mod hydrology;
mod kasitor_ground;
mod kharbranth_ground;
mod land;
mod monastery_ground;
mod narak_ground;
mod noise;
mod objects;
mod purelake;
mod rall_ground;
mod rift;
mod roads;
mod ruins;
pub mod shadesmar;
mod ships;
mod streams;
mod streets;
mod surface;
pub mod terrain_lint;
mod tower;
mod tower_ground;
mod town_plan;
mod valley;
mod vedenar_ground;
mod village;
mod waterfalls;
mod world_pack;
mod yeddaw_ground;

use glam::DVec2;
use roshar_pack::{NODE_QUADS, NODE_VERTS, NodeId, WorldPack, ZonePack};

pub use city::{WINDBLADES, drill_lanes, pens, windblade};
pub use geology::find_horneater_pool_vista;
pub use habitation::{
    find_nearest_shepherd_hut, find_river_confluence_vista, find_river_lait_vista, town_radius_m,
    villages,
};
pub use hydrology::{HydrologyReport, verify_world_hydrology};
pub use objects::{
    CellId, CellPlant, CellSolid, MATERIAL_RGB, OBJECT_TIERS, ObjectCell, ObjectTier, PAINTED_LODS,
    THERE, TIER_COUNT, built_colours, generate_object_cell, object_cell_ground_span,
    objects_in_node, solid_shrinks_with_distance,
};
pub use rall_ground::{ROOF_HALF_M, ROOF_M, overhang, shade_reach_m};
pub use ruins::ruins;
pub use streams::unresolved_rivers;
pub use surface::{
    REGION_TEXELS, SURFACE_CELL, Surface, TILE_MAX_LOD, TILE_TEXELS, sample_surface, texel_m,
    tile_texels,
};
pub use tower::dressed;
pub use valley::{valley_overlook, valley_trail};
pub use waterfalls::{FallVert, Waterfall, waterfalls};
pub use world_pack::{build_world_pack, build_world_pack_at};

/// For the development tools in `examples/` only.
#[doc(hidden)]
pub mod internals {
    pub use crate::geology::{WarpAnchor, filter_warp_anchors, geo_sample_at_scale};
    pub use crate::noise::{hash2, u64_to_f32};
}

/// Decode the base terrain of a freshly loaded pack and everything derived from it. Sampling does
/// this on first use, but panics on a corrupt pack.
pub fn prepare_world(world: &WorldPack) -> Result<(), String> {
    let land = land::Land::new(world)?;
    world.derived.get_or_init(|| land);
    Ok(())
}

/// Smooth ground or sea-floor height for views from orbit, about `size` metres per sample. The same
/// base terrain the ground is made of, so mountains stay where they are on approach.
pub fn overview_height(world: &WorldPack, p: DVec2, size: f64) -> f32 {
    land::land(world)
        .overview_height(p, size)
        .unwrap_or_else(|| world.sample_macro_height(p))
}

/// Sample the exact fine-detail geological + human-modified height at any world coordinate
/// using ground-truth `0.5 m` (`LOD 14`) scale.
///
/// This is the single source of truth shared across placement passes and cameras.
pub fn sample_height(world: &WorldPack, world_xy: DVec2) -> f32 {
    // Rivers already live in the indexed base terrain. Roads, buildings and
    // generated settlements change the cover only, so no tile context is needed.
    let geo = geology::geo_sample(world, world_xy);
    habitation::flattened_height(world_xy, geo.height, world.all_spots(), |_| {})
}

/// Height of the ground, unless water stands on it.
pub fn dry_ground(world: &WorldPack, xy: DVec2) -> Option<f32> {
    let geo = geology::geo_sample(world, xy);
    let z = habitation::flattened_height(xy, geo.height, world.all_spots(), |_| {});
    (!geo.is_water && z.is_finite() && z > roshar_pack::SEA_LEVEL_M + 0.2).then_some(z)
}

/// Where people go about on foot: dry ground, and the bottom of the Purelake.
pub fn walkable(world: &WorldPack, xy: DVec2) -> Option<f32> {
    let geo = geology::geo_sample(world, xy);
    if geo.ground == roshar_pack::Ground::PurelakeWater {
        return Some(geo.height - KNEES_M);
    }
    let z = habitation::flattened_height(xy, geo.height, world.all_spots(), |_| {});
    (!geo.is_water && z.is_finite() && z > roshar_pack::SEA_LEVEL_M + 0.2).then_some(z)
}

/// How far people sink in where the ground is drawn at the surface of shallow water.
const KNEES_M: f32 = 0.5;

/// What there is at one point of the ground, with everything that people made of it.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub height: f32,
    pub ground: roshar_pack::Ground,
    /// `0..1`, how much grows there.
    pub canopy: f32,
    /// Distance to the sea or a lake, negative in it.
    pub shore_m: f32,
    /// `0..1` inside a chasm.
    pub chasm: f32,
    /// `0..1` out of the wind.
    pub sheltered: f32,
}

pub fn site(world: &WorldPack, xy: DVec2) -> Site {
    let geo = geology::geo_sample(world, xy);
    let ctx = habitation::ZoneHabContext::for_bounds(world, xy, xy, habitation::Wild::All);
    let hab = habitation::apply_habitation_mod(xy, &geo, &ctx);
    let canopy = biology::compute_canopy(world.seed, xy, &geo, hab.ground, hab.cleared, 0.5);
    Site {
        height: hab.height,
        ground: hab.ground,
        canopy: canopy as f32 / 255.0,
        shore_m: geo.shore_m,
        chasm: geo.chasm,
        sheltered: geo.leeward.max(geo.lait_shelter),
    }
}

/// What someone on foot stands on at `xy`: its height, and whether water or beads are too deep there to wade.
pub fn footing(world: &WorldPack, xy: DVec2, shadesmar: bool) -> (f32, bool) {
    /// As deep as people go in.
    const WADE_M: f32 = 0.8;
    if shadesmar {
        let z = shadesmar::ground_z(world, xy) as f32;
        return (z, z < 0.05);
    }
    let geo = geology::geo_sample(world, xy);
    let z = habitation::flattened_height(xy, geo.height, world.all_spots(), |_| {});
    match geo.ground {
        // The Purelake is shallow everywhere.
        roshar_pack::Ground::PurelakeWater => (z - KNEES_M, false),
        _ => (
            z,
            geo.is_water && z > roshar_pack::SEA_LEVEL_M || z < roshar_pack::SEA_LEVEL_M - WADE_M,
        ),
    }
}

/// Fine ground (or water) directly below a camera. The regional height grid
/// smooths over ravines and can lie hundreds of metres above a valley floor.
pub fn camera_ground_z(world: &WorldPack, xy: DVec2) -> f64 {
    use roshar_pack::{SEA_LEVEL_M, WORLD_HEIGHT_M, WORLD_WIDTH_M};
    if !(0.0..=WORLD_WIDTH_M).contains(&xy.x) || !(0.0..=WORLD_HEIGHT_M).contains(&xy.y) {
        return SEA_LEVEL_M as f64;
    }
    let fine = sample_height(world, xy);
    let z = if fine.is_finite() {
        fine
    } else {
        world.sample_macro_height(xy)
    };
    z.max(SEA_LEVEL_M) as f64
}

/// Only the packed centre cover uses this shortcut. Vertices, flight, water,
/// vegetation, and the renderer all retain their own sampling. For a fine dry
/// cell with one natural material, interpolate the fields used for farming
/// and paving. The road and settlement painter still runs at the exact centre.
fn uniform_centre(q: [&geology::GeoSample; 4], step: f32) -> Option<geology::GeoSample> {
    let a = q[0];
    if q.iter().any(|g| {
        g.biome != a.biome
            || g.ground != a.ground
            || g.nation_id != a.nation_id
            || g.chasm != 0.0
            || g.shore_sdf_m > -3.0 * step
            || g.is_water
            || g.wetness != 0.0
    }) {
        return None;
    }
    let mean = |[a, b, c, d]: [f32; 4]| (a + b + c + d) * 0.25;
    Some(geology::GeoSample {
        height: mean(q.map(|g| g.height)),
        slope: mean(q.map(|g| g.slope)),
        floodplain: mean(q.map(|g| g.floodplain)),
        lait_shelter: mean(q.map(|g| g.lait_shelter)),
        ..*a
    })
}

/// Deterministically synthesize a detail `ZonePack` (`LOD 1..=14`) anywhere on Roshar
/// through the 3-stage Geological -> Biological -> Human Habitation pipeline.
pub fn generate_zone(world: &WorldPack, node: NodeId) -> ZonePack {
    let origin = node.origin_m();
    let size = node.size_m();
    let max_xy = origin + DVec2::splat(size);
    let step = size / NODE_QUADS as f64;
    let cell_size_m = step as f32;

    // The base terrain indexes river segments. Only warp anchors and local habitation need filtering.
    let warp_anchors = geology::filter_warp_anchors(world, origin, max_xy);

    let wild = habitation::Wild::at(node.lod);
    let hab_ctx = habitation::ZoneHabContext::for_bounds(world, origin, max_xy, wild);

    // At regional LOD 1..4, use smooth fractal-warped regional cover (no fine sub-grid Shale speckles).
    let use_macro_cover = node.lod <= 4;

    // 1. Evaluate `33 × 33` vertex heights, canopy, continuous `shore_sdf`, and downstream `water_flow`
    //    (using exact integer global indices so neighboring tiles at the same LOD compute bit-identical shared edges!).
    let v_count = NODE_VERTS * NODE_VERTS;
    let mut samples = (step <= 2.0).then(|| Vec::with_capacity(v_count));
    let mut heights = Vec::with_capacity(v_count);
    let mut canopy = Vec::with_capacity(v_count);
    let mut shore_sdf = Vec::with_capacity(v_count);
    let mut water_flow = Vec::with_capacity(v_count);
    let mut min_z = f32::MAX;
    let mut max_z = f32::MIN;

    let base_gx = (node.x as u64) * (NODE_QUADS as u64);
    let base_gy = (node.y as u64) * (NODE_QUADS as u64);

    let xs: Vec<f64> = (0..NODE_VERTS)
        .map(|v| (base_gx + v as u64) as f64 * step)
        .collect();
    let ys: Vec<f64> = (0..NODE_VERTS)
        .map(|v| (base_gy + v as u64) as f64 * step)
        .collect();
    geology::for_each_geo_sample(
        world,
        &xs,
        &ys,
        &warp_anchors,
        cell_size_m,
        use_macro_cover,
        |xy, geo| {
            if let Some(samples) = &mut samples {
                samples.push(*geo);
            }
            let hab = habitation::apply_habitation_mod(xy, geo, &hab_ctx);
            let can =
                biology::compute_canopy(world.seed, xy, geo, hab.ground, hab.cleared, cell_size_m);
            let sdf_u8 = ((hab.shore_sdf_m / 16.0).clamp(-1.0, 1.0) * 127.0 + 128.0).round() as u8;
            let flow_u8 = (hab.water_flow.clamp(0.0, 1.0) * 255.0).round() as u8;

            min_z = min_z.min(hab.height);
            max_z = max_z.max(hab.height);
            heights.push(hab.height);
            canopy.push(can);
            shore_sdf.push(sdf_u8);
            water_flow.push(flow_u8);
        },
    );

    // 2. Evaluate `32 × 32` cell-centre ground cover, biomes, and hydrological wetness.
    let c_count = (NODE_QUADS * NODE_QUADS) as usize;
    let mut cover = Vec::with_capacity(c_count);
    let mut biomes = Vec::with_capacity(c_count);
    let mut wetness = Vec::with_capacity(c_count);

    let xs: Vec<f64> = (0..NODE_QUADS)
        .map(|c| ((base_gx + c as u64) as f64 + 0.5) * step)
        .collect();
    let ys: Vec<f64> = (0..NODE_QUADS)
        .map(|c| ((base_gy + c as u64) as f64 + 0.5) * step)
        .collect();
    let grid = geology::NoiseGrid::new(world.seed, &xs, &ys, cell_size_m);
    for (j, &y) in ys.iter().enumerate() {
        for (i, &x) in xs.iter().enumerate() {
            let xy = DVec2::new(x, y);
            let geo = samples
                .as_ref()
                .and_then(|samples| {
                    let k = j * NODE_VERTS + i;
                    let q = [k, k + 1, k + NODE_VERTS, k + NODE_VERTS + 1].map(|v| &samples[v]);
                    uniform_centre(q, cell_size_m)
                })
                .unwrap_or_else(|| {
                    grid.point(j * xs.len() + i).sample(
                        world,
                        xy,
                        &warp_anchors,
                        cell_size_m,
                        use_macro_cover,
                    )
                });
            let hab = habitation::apply_habitation_mod(xy, &geo, &hab_ctx);
            cover.push(hab.ground);
            biomes.push(geo.biome);
            wetness.push((hab.wetness.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }

    ZonePack {
        id: node,
        heights,
        cover,
        biomes,
        canopy,
        wetness,
        shore_sdf,
        water_flow,
        min_z,
        max_z,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;
    use glam::Vec3;
    use roshar_lore::WorldSource;
    use roshar_pack::{
        Biome, FloraSpecies, Ground, LOD0_COVER_SIDE, LOD0_VERTS, MAX_LOD, Material, NationMeta,
        REGION_COLS, REGION_COUNT, REGION_ROWS, RoadSpline, Settlement, SettlementKind, Shape,
        Solid, SpotOverride, WORLD_HEIGHT_M, WORLD_WIDTH_M,
    };
    use roshar_pack::{Flatten, FlattenHeight, FlattenShape};

    /// Terrain tile plus the objects standing on it (detail nodes only).
    struct ZoneWithObjects {
        zone: ZonePack,
        solids: Vec<Solid>,
        flora: Vec<roshar_pack::FloraInstance>,
    }
    impl std::ops::Deref for ZoneWithObjects {
        type Target = ZonePack;
        fn deref(&self) -> &ZonePack {
            &self.zone
        }
    }
    fn generate_zone(world: &WorldPack, node: NodeId) -> ZoneWithObjects {
        let (solids, flora) = if node.lod >= 9 {
            objects_in_node(world, node)
        } else {
            Default::default()
        };
        ZoneWithObjects {
            zone: super::generate_zone(world, node),
            solids,
            flora,
        }
    }

    /// Build a compact synthetic `WorldSource` covering Ocean, Shinovar, Misted Mountains,
    /// Alethkar, Purelake, and Shattered Plains for fast, thorough unit tests.
    pub(crate) fn synthetic_world_source() -> WorldSource {
        let nations = vec![
            NationMeta {
                id: 0,
                slug: "ocean".into(),
                name: "Oceans".into(),
                primary_biome: Biome::Ocean,
                pop_density: 0.0,
                storm_exposure: 0.7,
                arch_tint: [0.8, 0.8, 0.8],
                center: DVec2::new(100_000.0, 100_000.0),
            },
            NationMeta {
                id: 1,
                slug: "shinovar".into(),
                name: "Shinovar".into(),
                primary_biome: Biome::Shinovar,
                pop_density: 45.0,
                storm_exposure: 0.08,
                arch_tint: [0.92, 0.90, 0.84],
                center: DVec2::new(WORLD_WIDTH_M * 0.15, WORLD_HEIGHT_M * 0.50),
            },
            NationMeta {
                id: 2,
                slug: "misted".into(),
                name: "Misted Mountains".into(),
                primary_biome: Biome::MistedMountains,
                pop_density: 1.5,
                storm_exposure: 0.55,
                arch_tint: [0.82, 0.84, 0.88],
                center: DVec2::new(WORLD_WIDTH_M * 0.24, WORLD_HEIGHT_M * 0.50),
            },
            NationMeta {
                id: 3,
                slug: "purelake".into(),
                name: "Purelake".into(),
                primary_biome: Biome::Purelake,
                pop_density: 12.0,
                storm_exposure: 0.55,
                arch_tint: [0.88, 0.84, 0.76],
                center: DVec2::new(WORLD_WIDTH_M * 0.45, WORLD_HEIGHT_M * 0.58),
            },
            NationMeta {
                id: 4,
                slug: "alethkar".into(),
                name: "Alethkar".into(),
                primary_biome: Biome::AlethiHeartland,
                pop_density: 55.0,
                storm_exposure: 0.88,
                arch_tint: [0.90, 0.88, 0.84],
                center: DVec2::new(WORLD_WIDTH_M * 0.68, WORLD_HEIGHT_M * 0.58),
            },
            NationMeta {
                id: 5,
                slug: "shattered_plains".into(),
                name: "Shattered Plains".into(),
                primary_biome: Biome::ShatteredPlains,
                pop_density: 8.0,
                storm_exposure: 0.96,
                arch_tint: [0.88, 0.84, 0.78],
                center: DVec2::new(WORLD_WIDTH_M * 0.80, WORLD_HEIGHT_M * 0.38),
            },
        ];

        let kholinar_pos = DVec2::new(WORLD_WIDTH_M * 0.68, WORLD_HEIGHT_M * 0.58);
        let warcamp_pos = DVec2::new(WORLD_WIDTH_M * 0.78, WORLD_HEIGHT_M * 0.39);
        let settlements = vec![
            Settlement {
                name: "Kholinar".into(),
                region_id: 4,
                pos: kholinar_pos,
                kind: SettlementKind::Capital,
                population: 120_000,
                has_oathgate: true,
                seed: 101,
            },
            Settlement {
                name: "Alethi Warcamps".into(),
                region_id: 5,
                pos: warcamp_pos,
                kind: SettlementKind::Warcamp,
                population: 80_000,
                has_oathgate: false,
                seed: 202,
            },
        ];

        let roads = vec![RoadSpline {
            name: "King's Road".into(),
            width_m: 16.0,
            paved: true,
            points: vec![kholinar_pos, warcamp_pos],
        }];

        let spots = vec![SpotOverride {
            ships: Vec::new(),
            bridges: Vec::new(),
            name: "Test Plaza".into(),
            center: kholinar_pos + DVec2::new(400.0, 0.0),
            radius_m: 60.0,
            flatten: vec![Flatten {
                shape: FlattenShape::Circle { radius_m: 40.0 },
                center: Vec2::ZERO,
                feather_m: 15.0,
                height: FlattenHeight::Absolute(225.0),
                level_m: 225.0,
            }],
            ground: Some(Ground::Foundation),
            clear_flora: true,
            streams: Vec::new(),
            effects: Vec::new(),
            solids: vec![Solid {
                pos: Vec3::new(0.0, 0.0, 12.0),
                rot: glam::Quat::IDENTITY,
                half: Vec3::new(12.0, 12.0, 12.0),
                shape: Shape::SteppedTier,
                material: Material::DarkAshlar,
                tint: [1.0, 1.0, 1.0],
                min_lod: 5,
            }],
        }];

        WorldSource {
            territories: Default::default(),
            cities: Vec::new(),
            warcamps: Vec::new(),
            scenes: Vec::new(),
            lore: Default::default(),
            seed: 42_1337,
            nations,
            settlements,
            roads,
            spots,
            landmarks: Vec::new(),
            terrain: synthetic_controls(),
        }
    }

    fn synthetic_controls() -> roshar_lore::terrain::TerrainControls {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        roshar_lore::terrain::load_terrain_controls(std::path::Path::new(dir)).unwrap()
    }

    /// The synthetic continent on a coarse, quickly solved base terrain.
    pub(crate) fn synthetic_world() -> WorldPack {
        static WORLD: std::sync::OnceLock<WorldPack> = std::sync::OnceLock::new();
        WORLD
            .get_or_init(|| build_world_pack_at(&synthetic_world_source(), 10_240.0))
            .clone()
    }

    /// The compiled pack, when it has been built.
    /// All tests share it: loading takes seconds.
    pub(crate) fn real_world() -> Option<&'static WorldPack> {
        static WORLD: std::sync::OnceLock<Option<WorldPack>> = std::sync::OnceLock::new();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../world/build/roshar.world"
        );
        WORLD
            .get_or_init(|| {
                let world = roshar_pack::codec::decode_world(&std::fs::read(path).ok()?).unwrap();
                prepare_world(&world).unwrap();
                Some(world)
            })
            .as_ref()
    }

    #[test]
    fn world_pack_regions_are_seamless_and_storm_shadowed() {
        let world = synthetic_world();
        assert_eq!(world.regions.len(), REGION_COUNT);

        // Verify bit-exact shared edge heights across all 240 LOD 0 regions!
        for ry in 0..REGION_ROWS {
            for rx in 0..REGION_COLS {
                let r = world.region(rx, ry);
                assert_eq!(r.heights.len(), LOD0_VERTS * LOD0_VERTS);
                assert_eq!(r.cover.len(), (LOD0_COVER_SIDE * LOD0_COVER_SIDE) as usize);
                if rx + 1 < REGION_COLS {
                    let east = world.region(rx + 1, ry);
                    for vy in 0..LOD0_VERTS {
                        let a = r.heights[vy * LOD0_VERTS + (LOD0_VERTS - 1)];
                        let b = east.heights[vy * LOD0_VERTS];
                        assert_eq!(a, b, "horizontal LOD 0 seam at ({rx},{ry}) row {vy}");
                    }
                }
                if ry + 1 < REGION_ROWS {
                    let north = world.region(rx, ry + 1);
                    for vx in 0..LOD0_VERTS {
                        let a = r.heights[(LOD0_VERTS - 1) * LOD0_VERTS + vx];
                        let b = north.heights[vx];
                        assert_eq!(a, b, "vertical LOD 0 seam at ({rx},{ry}) col {vx}");
                    }
                }
            }
        }

        // Verify Misted Mountains rain-shadow reduces Shinovar storm exposure vs eastern Roshar.
        let (_, shin, _, shin_storm, _) =
            world.sample_macro_cell(DVec2::new(WORLD_WIDTH_M * 0.17, WORLD_HEIGHT_M * 0.50));
        let (_, _, _, east_storm, _) =
            world.sample_macro_cell(DVec2::new(WORLD_WIDTH_M * 0.82, WORLD_HEIGHT_M * 0.40));
        assert_eq!(shin, Biome::Shinovar);
        assert!(
            east_storm > shin_storm + 0.35,
            "expected eastern storm ({east_storm}) >> Shinovar ({shin_storm})"
        );

        // Verify synthetic continental hydrology passes all global invariants!
        let synth_report = verify_world_hydrology(&world)
            .expect("synthetic WorldPack hydrology must pass all global invariants");
        assert!(
            synth_report.total_rivers >= 6,
            "expected synthetic hydrology network, got {}",
            synth_report.total_rivers
        );
        assert!(
            synth_report.ocean_mouths > 0 && synth_report.purelake_mouths > 0,
            "expected both Ocean and Purelake outlets in synthetic watershed: {synth_report}"
        );
    }

    /// Row-wise noise must match point evaluation exactly.
    #[test]
    fn grid_evaluation_is_bit_identical_to_point_evaluation() {
        let mut worlds = vec![synthetic_world()];
        worlds.extend(real_world().cloned());
        for world in &worlds {
            let mut sites: Vec<DVec2> =
                world.settlements.iter().step_by(5).map(|s| s.pos).collect();
            for r in world.rivers.iter().step_by(7) {
                sites.push(r.points[r.points.len() / 2]);
                sites.push(*r.points.last().unwrap());
            }
            for (i, p) in sites.iter().enumerate() {
                let lod = 1 + (i % MAX_LOD as usize) as u8;
                let s = NodeId::new(lod, 0, 0).size_m();
                let node = NodeId::new(lod, (p.x / s) as u32, (p.y / s) as u32);
                let (o, step) = (node.origin_m(), s / NODE_QUADS as f64);
                let max = o + DVec2::splat(s);
                let anchors = geology::filter_warp_anchors(world, o, max);
                let xs: Vec<f64> = (0..=NODE_QUADS).map(|v| o.x + v as f64 * step).collect();
                let ys: Vec<f64> = (0..=NODE_QUADS).map(|v| o.y + v as f64 * step).collect();
                let (cell, mac) = (step as f32, lod <= 4);
                geology::for_each_geo_sample(world, &xs, &ys, &anchors, cell, mac, |xy, g| {
                    let r = geology::geo_sample_at_scale(world, xy, &anchors, cell, mac);
                    assert_eq!(g.height.to_bits(), r.height.to_bits(), "{node:?} {xy}");
                    assert_eq!(format!("{g:?}"), format!("{r:?}"), "{node:?} {xy}");
                });
            }
        }
    }

    /// Hero landforms must build up over several LODs: a vertex shared by LOD `n` and `n + 1` may
    /// not move by more than a fraction of the coarser cell.
    /// Buildings on the Tai-na islands are visible from 14 km, where terrain is drawn at LOD 7.
    #[test]
    fn tai_na_islands_exist_in_terrain_where_their_buildings_are_visible() {
        let Some(world) = real_world() else { return };
        let p = DVec2::new(2_666_496.0, 2_281_472.0);
        for lod in 7..=12u8 {
            let s = NodeId::new(lod, 0, 0).size_m();
            let id = NodeId::new(lod, (p.x / s) as u32, (p.y / s) as u32);
            let g = ((p - id.origin_m()) / s * NODE_QUADS as f64).round();
            let h =
                super::generate_zone(world, id).heights[g.y as usize * NODE_VERTS + g.x as usize];
            assert!(h > 20.0, "LOD {lod}: island centre at {h:.0} m");
        }
    }

    #[test]
    fn hero_sites_have_no_height_jumps_between_lods() {
        let Some(world) = real_world() else { return };
        for (name, x, y) in [
            ("Kasitor", 1_272_050.0, 2_383_500.0),
            ("Kharbranth", 3_083_650.0, 839_800.0),
            ("Thaylen", 3_157_150.0, 472_000.0),
            ("Vedenar", 3_303_600.0, 1_096_480.0),
            ("Rathalas", 4_126_100.0, 1_270_300.0),
            ("Shallow Crypts", 4_388_550.0, 443_600.0),
            ("Yeddaw", 1_765_376.0, 1_044_480.0),
            ("Rall Elorim", 1_615_500.0, 2_635_500.0),
            ("Narak", 4_501_504.0, 937_984.0),
            ("Akinah", 419_060.0, 1_496_828.0),
            ("Nightwatcher", 2_347_008.0, 1_105_920.0),
        ] {
            let mut line = format!("{name:>14}:");
            for lod in 1..=9u8 {
                let step = NodeId::new(lod, 0, 0).size_m() / NODE_QUADS as f64;
                let at = |xy: DVec2, lod: u8| {
                    let cell = (NodeId::new(lod, 0, 0).size_m() / NODE_QUADS as f64) as f32;
                    let anchors = geology::filter_warp_anchors(world, xy, xy);
                    let hab = habitation::ZoneHabContext::for_bounds(
                        world,
                        xy,
                        xy,
                        habitation::Wild::at(lod),
                    );
                    let g = geology::geo_sample_at_scale(world, xy, &anchors, cell, lod <= 4);
                    habitation::apply_habitation_mod(xy, &g, &hab).height
                };
                let stride = (180.0 / step).ceil() * step;
                let n = (2_400.0 / stride).ceil() as i64;
                let c = (DVec2::new(x, y) / step).round() * step;
                let mut worst = (0.0f32, c);
                for j in -n..=n {
                    for i in -n..=n {
                        let xy = c + DVec2::new(i as f64, j as f64) * stride;
                        let d = (at(xy, lod) - at(xy, lod + 1)).abs();
                        if d > worst.0 {
                            worst = (d, xy);
                        }
                    }
                }
                line += &format!(" {:>5.0}", worst.0);
                let limit = 60.0f32.max(0.35 * step as f32);
                assert!(
                    worst.0 <= limit,
                    "{name}: LOD {lod}->{} moves {:.0} m (limit {limit:.0}) at {}",
                    lod + 1,
                    worst.0,
                    worst.1
                );
            }
            println!("{line}");
        }
    }

    #[test]
    fn fine_packed_cover_matches_explicit_centre_samples() {
        let Some(world) = real_world() else { return };
        // Open country, a river bank, chasm country and settlements.
        let points = [(4110.0, 1740.0), (2642.871, 1148.976), (4501.504, 937.984)]
            .map(|(x, y)| DVec2::new(x, y) * 1e3);
        for lod in 12..=MAX_LOD {
            let size = NodeId::new(lod, 0, 0).size_m();
            let step = size / NODE_QUADS as f64;
            for p in points
                .into_iter()
                .chain(world.settlements.iter().step_by(8).map(|s| s.pos))
            {
                let id = NodeId::new(lod, (p.x / size) as u32, (p.y / size) as u32);
                let actual = super::generate_zone(world, id);
                let origin = id.origin_m();
                let anchors = geology::filter_warp_anchors(world, origin, origin + size);
                let ctx = habitation::ZoneHabContext::for_bounds(
                    world,
                    origin,
                    origin + size,
                    habitation::Wild::All,
                );
                for i in 0..actual.cover.len() {
                    let x = i % NODE_QUADS as usize;
                    let y = i / NODE_QUADS as usize;
                    let xy = origin + (DVec2::new(x as f64, y as f64) + 0.5) * step;
                    let geo = geology::geo_sample_at_scale(world, xy, &anchors, step as f32, false);
                    let h = habitation::apply_habitation_mod(xy, &geo, &ctx);
                    assert_eq!(
                        (actual.cover[i], actual.biomes[i], actual.wetness[i]),
                        (h.ground, geo.biome, (h.wetness * 255.0).round() as u8),
                        "{xy} at LOD {lod}"
                    );
                }
            }
        }
    }

    #[test]
    fn zone_edges_are_seamless_deterministic_and_match_sample_height() {
        let world = synthetic_world();

        for lod in [4u8, 8, 12, MAX_LOD] {
            let x = (REGION_COLS << lod) * 7 / 10;
            let y = (REGION_ROWS << lod) * 5 / 10;
            let a = generate_zone(&world, NodeId::new(lod, x, y));
            let b = generate_zone(&world, NodeId::new(lod, x + 1, y));
            let c = generate_zone(&world, NodeId::new(lod, x, y + 1));
            let a2 = generate_zone(&world, NodeId::new(lod, x, y));

            assert_eq!(a.heights, a2.heights, "determinism failed at lod {lod}");
            assert_eq!(a.cover, a2.cover);
            assert_eq!(a.solids, a2.solids);
            assert_eq!(a.flora, a2.flora);

            for vy in 0..NODE_VERTS {
                assert_eq!(
                    a.heights[vy * NODE_VERTS + (NODE_VERTS - 1)],
                    b.heights[vy * NODE_VERTS],
                    "east seam mismatch at lod {lod} vy {vy}"
                );
                assert_eq!(
                    a.shore_sdf[vy * NODE_VERTS + (NODE_VERTS - 1)],
                    b.shore_sdf[vy * NODE_VERTS],
                    "east shore_sdf seam mismatch at lod {lod} vy {vy}"
                );
                assert_eq!(
                    a.water_flow[vy * NODE_VERTS + (NODE_VERTS - 1)],
                    b.water_flow[vy * NODE_VERTS],
                    "east water_flow seam mismatch at lod {lod} vy {vy}"
                );
            }
            for vx in 0..NODE_VERTS {
                assert_eq!(
                    a.heights[(NODE_VERTS - 1) * NODE_VERTS + vx],
                    c.heights[vx],
                    "north seam mismatch at lod {lod} vx {vx}"
                );
                assert_eq!(
                    a.shore_sdf[(NODE_VERTS - 1) * NODE_VERTS + vx],
                    c.shore_sdf[vx],
                    "north shore_sdf seam mismatch at lod {lod} vx {vx}"
                );
                assert_eq!(
                    a.water_flow[(NODE_VERTS - 1) * NODE_VERTS + vx],
                    c.water_flow[vx],
                    "north water_flow seam mismatch at lod {lod} vx {vx}"
                );
            }

            let corner_h = sample_height(&world, a.id.origin_m());
            if lod == MAX_LOD {
                // At LOD 13 (1.0 m spacing), band-limited zone matches ground-truth sample_height bit-for-bit!
                assert_eq!(a.heights[0], corner_h, "sample_height mismatch at MAX_LOD");
            } else if lod == 12 {
                // At LOD 12 (2.0 m spacing), only the 2.0 m micro-ripple differs (< 0.15 m).
                assert!(
                    (a.heights[0] - corner_h).abs() < 0.25,
                    "LOD 12 height diverged from sample_height: {} vs {}",
                    a.heights[0],
                    corner_h
                );
            }
        }
    }

    #[test]
    fn shattered_plains_band_limited_chasms_and_wilderness_huts_work() {
        let mut world = synthetic_world();
        let sp_center = world.terrain.shattered_center;
        let rx = (sp_center.x / roshar_pack::REGION_SIZE_M) as u32;
        let ry = (sp_center.y / roshar_pack::REGION_SIZE_M) as u32;
        let reg = &mut world.regions[(ry * REGION_COLS + rx) as usize];
        for b in &mut reg.biomes {
            *b = Biome::ShatteredPlains;
        }
        for p in &mut reg.population {
            *p = 64;
        }

        // LOD 3 cells of 1 km cannot draw chasms and must not speckle.
        let s3 = NodeId::new(3, 0, 0).size_m();
        let node3 = NodeId::new(3, (sp_center.x / s3) as u32, (sp_center.y / s3) as u32);
        assert!(
            !generate_zone(&world, node3)
                .cover
                .contains(&Ground::ChasmRock)
        );

        // Mid LOD 8 (`cell_size_m = 32 m`) -> smooth broad canyon depressions (> 28 m relief) & ChasmRock!
        let s8 = NodeId::new(8, 0, 0).size_m();
        let node8 = NodeId::new(8, (sp_center.x / s8) as u32, (sp_center.y / s8) as u32);
        let zone8 = generate_zone(&world, node8);
        assert!(
            zone8.max_z - zone8.min_z > 28.0,
            "expected Shattered Plains LOD 8 chasm relief > 28 m, got {}",
            zone8.max_z - zone8.min_z
        );
        assert!(
            zone8.cover.contains(&Ground::ChasmRock),
            "expected ChasmRock inside Shattered Plains chasms"
        );
        assert!(
            zone8.cover.contains(&Ground::Cremstone),
            "expected Cremstone on Shattered Plains plateaus"
        );

        // Verify procedural wilderness shepherd's huts spawn with organic yards in Alethi countryside!
        let aleth_xy = DVec2::new(WORLD_WIDTH_M * 0.62, WORLD_HEIGHT_M * 0.56);
        let arx = (aleth_xy.x / roshar_pack::REGION_SIZE_M) as u32;
        let ary = (aleth_xy.y / roshar_pack::REGION_SIZE_M) as u32;
        let areg = &mut world.regions[(ary * REGION_COLS + arx) as usize];
        for b in &mut areg.biomes {
            *b = Biome::AlethiHeartland;
        }
        for p in &mut areg.population {
            *p = 110;
        }
        let hut = find_nearest_shepherd_hut(&world, aleth_xy, 4000.0);
        assert!(
            hut.is_some(),
            "expected at least one wilderness shepherd hut within 4 km"
        );
        let (hut_xy, _) = hut.unwrap();
        let z12_s = NodeId::new(12, 0, 0).size_m();
        let hut_node = NodeId::new(12, (hut_xy.x / z12_s) as u32, (hut_xy.y / z12_s) as u32);
        let hut_zone = generate_zone(&world, hut_node);
        assert!(
            hut_zone.solids.iter().any(|s| s.shape == Shape::StormWedge),
            "expected StormWedge shepherd hut solid"
        );
        assert!(
            hut_zone.cover.contains(&Ground::TroddenEarth),
            "expected cleared TroddenEarth yard around shepherd hut"
        );
    }

    #[test]
    fn shinovar_spawns_varied_multi_height_oak_and_pine_stands() {
        let mut world = synthetic_world();
        let shin_xy = DVec2::new(WORLD_WIDTH_M * 0.15, WORLD_HEIGHT_M * 0.50);
        let rx = (shin_xy.x / roshar_pack::REGION_SIZE_M) as u32;
        let ry = (shin_xy.y / roshar_pack::REGION_SIZE_M) as u32;
        let reg = &mut world.regions[(ry * REGION_COLS + rx) as usize];
        for b in &mut reg.biomes {
            *b = Biome::Shinovar;
        }

        // Scan a 2×2 cluster of LOD 11 tiles (256 m × 256 m) in Shinovar.
        let s11 = NodeId::new(11, 0, 0).size_m();
        let bx = (shin_xy.x / s11) as u32;
        let by = (shin_xy.y / s11) as u32;
        let mut oaks = 0usize;
        let mut pines = 0usize;
        let mut min_h = f32::MAX;
        let mut max_h = 0.0f32;
        for dy in 0..2 {
            for dx in 0..2 {
                let z = generate_zone(&world, NodeId::new(11, bx + dx, by + dy));
                for f in &z.flora {
                    match f.species {
                        FloraSpecies::ShinOak => {
                            oaks += 1;
                            min_h = min_h.min(f.height);
                            max_h = max_h.max(f.height);
                        }
                        FloraSpecies::ShinPine => {
                            pines += 1;
                            min_h = min_h.min(f.height);
                            max_h = max_h.max(f.height);
                        }
                        _ => {}
                    }
                }
            }
        }
        assert!(oaks > 15, "expected lush ShinOak stand, got {oaks}");
        assert!(pines > 15, "expected lush ShinPine stand, got {pines}");
        assert!(
            min_h >= 6.9 && max_h <= 24.1 && (max_h - min_h) > 8.0,
            "expected varied Shinovar tree heights in 7..24 m, got {min_h:.1}..{max_h:.1} m"
        );
    }

    /// Towns stand on natural ground: only authored `flatten` entries change its height.
    #[test]
    fn only_authored_entries_level_the_ground() {
        let Some(world) = real_world() else { return };
        let entry_near = |xy: DVec2| {
            world.spots.iter().any(|sp| {
                sp.flatten.iter().any(|f| {
                    let o = sp.center + f.center.as_dvec2();
                    xy.distance(o) < (f.reach_m() + f.feather_m) as f64 + 1.0
                })
            })
        };
        let heights = |xy: DVec2| {
            let hab = habitation::ZoneHabContext::for_bounds(world, xy, xy, habitation::Wild::All);
            let g = geology::geo_sample(world, xy);
            let h = habitation::apply_habitation_mod(xy, &g, &hab).height;
            (g.height, h)
        };
        let mut natural = 0;
        for s in &world.settlements {
            // In the middle of Rall Elorim lies its reservoir.
            let on_water = s.name.contains("Relu-na") || s.pos == rall_ground::CENTER;
            if s.kind != SettlementKind::PurelakeStiltVillage && !on_water {
                let g = geology::geo_sample(world, s.pos);
                assert!(
                    !g.is_water && g.height > 0.5,
                    "{} stands in water ({:.1} m)",
                    s.name,
                    g.height
                );
            }
            let r = s.kind.radius_m() as f64;
            for k in 0..60 {
                let xy = s.pos + DVec2::from_angle(k as f64 * 2.399) * r * (k as f64 / 60.0).sqrt();
                let (ground, h) = heights(xy);
                if !entry_near(xy) {
                    assert_eq!(h, ground, "{} is levelled at {xy}", s.name);
                    natural += 1;
                }
            }
        }
        // The entries themselves do level it.
        for sp in world.spots.iter().filter(|sp| !sp.flatten.is_empty()) {
            let levelled = sp.flatten.iter().any(|f| {
                // Its middle may lie at the height of the ground.
                (0..8).any(|k| {
                    let off = f.center.as_dvec2() + DVec2::from_angle(k as f64 * 0.8) * 15.0;
                    let (ground, h) = heights(sp.center + off);
                    ground != h
                })
            });
            assert!(levelled, "{} levels nothing", sp.name);
        }
        assert!(natural > 1_000, "{natural} natural");
        // Inside an entry that follows the ground, the floor is level.
        for sp in &world.spots {
            for f in &sp.flatten {
                let at = |o: DVec2| sample_height(world, sp.center + f.center.as_dvec2() + o);
                let d = at(DVec2::ZERO) - at(DVec2::new(20.0, 15.0));
                assert!(d.abs() < 0.3, "{}: floor falls {d:.2} m", sp.name);
            }
        }
    }

    /// Terrain decides what grows and who lives where, never the other way round.
    #[test]
    fn biomes_nations_and_people_never_shape_the_ground() {
        let Some(world) = real_world() else { return };
        let mut other = world.clone();
        other.derived = Default::default();
        let regions = other.regions.len();
        for (i, r) in other.regions.iter_mut().enumerate() {
            let from = &world.regions[(i * 77 + 31) % regions];
            let n = r.biomes.len();
            r.nation_id = from.nation_id;
            r.dominant_biome = from.dominant_biome;
            for c in 0..n {
                let k = (c * 389 + i * 17) % n;
                r.biomes[c] = from.biomes[k];
                r.cover[c] = from.cover[k];
                r.population[c] = from.population[k];
                r.storm_exposure[c] = from.storm_exposure[k];
            }
        }
        for n in &mut other.nations {
            n.primary_biome = Biome::Shinovar;
        }
        let (mut land_n, mut craters) = (0, 0);
        let mut check = |p: DVec2| {
            let near_spot = world
                .spots
                .iter()
                .any(|s| p.distance(s.center) < s.radius_m as f64 + 1_000.0);
            if near_spot {
                return;
            }
            let (a, b) = (sample_height(world, p), sample_height(&other, p));
            assert_eq!(a, b, "height at {p} depends on the biome maps");
            land_n += (a > 0.0) as i32;
        };
        let terrain = land::land(world);
        let calderas = terrain.calderas();
        let villages = calderas.iter().filter(|c| c.has_village()).count();
        assert!(villages > 0, "no habitable calderas");
        let mut lowest = f32::INFINITY;
        for c in calderas {
            let s = terrain.base().unwrap().sample(c.center, c.radius_m);
            lowest = lowest.min(s.height);
            assert!(
                s.height >= 1_300.0 && s.river_m.is_infinite(),
                "crater at {:?}",
                c.center
            );
            craters += 1;
            for k in 0..24 {
                let d = DVec2::from_angle(k as f64 * 2.399) * c.reach_m() as f64 * k as f64 / 24.0;
                check(c.center + d);
            }
        }
        for k in 0..24_000u64 {
            let f = |a: f64| (k as f64 * a).fract();
            check(DVec2::new(
                f(0.754_877_666) * WORLD_WIDTH_M,
                f(0.569_840_291) * WORLD_HEIGHT_M,
            ));
        }
        eprintln!("{craters} craters, {villages} habitable, lowest natural bench {lowest:.0} m");
        assert!(
            land_n > 8_000 && craters > 8,
            "{land_n} land samples, {craters} craters"
        );
    }

    #[test]
    pub(crate) fn real_world_pack_landmarks_and_zone_perf() {
        let Some(world) = real_world() else { return };

        // Verify canonical settlements stay accurately placed on land (warp attenuated to 0)!
        for s in &world.settlements {
            if s.kind == SettlementKind::PurelakeStiltVillage {
                continue;
            }
            let raw_h = world.sample_macro_height(s.pos);
            let m = geology::sample_macro_smooth(world, s.pos);
            assert!(
                (m.macro_h - raw_h).abs() < 1e-3,
                "canonical settlement '{}' shifted under domain warp: {} vs {}",
                s.name,
                m.macro_h,
                raw_h
            );
        }

        let probes: &[(&str, DVec2, u8)] = &[
            (
                "Regional East (LOD 2)",
                DVec2::new(4_150_000.0, 1_350_000.0),
                2,
            ),
            (
                "Shattered Plains coarse (LOD 5)",
                DVec2::new(4_440_000.0, 955_000.0),
                5,
            ),
            (
                "Shattered Plains (LOD 8)",
                DVec2::new(4_440_000.0, 955_000.0),
                8,
            ),
            (
                "Shattered Plains (LOD 12)",
                DVec2::new(4_440_000.0, 955_000.0),
                12,
            ),
            (
                "Shattered Plains (LOD 13)",
                DVec2::new(4_440_000.0, 955_000.0),
                13,
            ),
            (
                "Alethi Warcamps (LOD 11)",
                DVec2::new(4_362_240.0, 970_752.0),
                11,
            ),
            (
                "Kholinar (LOD 10)",
                DVec2::new(4_108_288.0, 1_699_840.0),
                10,
            ),
            ("Urithiru (LOD 9)", DVec2::new(2_420_736.0, 1_257_472.0), 9),
            (
                "Purelake Stilt Village (LOD 11)",
                DVec2::new(2_281_472.0, 1_691_648.0),
                11,
            ),
            (
                "Shinovar Monastery (LOD 11)",
                DVec2::new(1_011_712.0, 1_773_568.0),
                11,
            ),
            (
                "Shinovar Forest rim (LOD 10)",
                DVec2::new(1_011_912.0, 1_773_568.0),
                10,
            ),
            (
                "Shinovar Forest closeup (LOD 13)",
                DVec2::new(1_012_150.0, 1_773_800.0),
                13,
            ),
        ];

        for &(label, xy, lod) in probes {
            let s = NodeId::new(lod, 0, 0).size_m();
            let node = NodeId::new(lod, (xy.x / s) as u32, (xy.y / s) as u32);
            let t0 = std::time::Instant::now();
            let zone = generate_zone(world, node);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            println!(
                "{label}: {ms:.2} ms | z={:.1}..{:.1} m | solids={} | flora={}",
                zone.min_z,
                zone.max_z,
                zone.solids.len(),
                zone.flora.len()
            );
            assert!(zone.min_z.is_finite() && zone.max_z.is_finite());
        }

        // Verify a real wilderness shepherd's hut exists near Frostlands / Alethkar borderlands!
        let hut = find_nearest_shepherd_hut(world, DVec2::new(3_950_000.0, 1_550_000.0), 4_000.0)
            .expect("expected wilderness shepherd hut in Alethi countryside");
        let s13 = NodeId::new(13, 0, 0).size_m();
        let hut_node = NodeId::new(13, (hut.0.x / s13) as u32, (hut.0.y / s13) as u32);
        let t0 = std::time::Instant::now();
        let hut_zone = generate_zone(world, hut_node);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!(
            "Wilderness Shepherd Hut (LOD 13) at ({:.1}, {:.1}, z={:.1}): {ms:.2} ms | solids={} | flora={}",
            hut.0.x,
            hut.0.y,
            hut.1,
            hut_zone.solids.len(),
            hut_zone.flora.len()
        );
        assert!(!hut_zone.solids.is_empty(), "expected shepherd hut solids");

        // Verify Shattered Plains chasm bridges seat cleanly onto BOTH plateau lips
        // (neither end floating!) and emit anchored stone abutment plinths.
        let sp_anchor = DVec2::new(4_440_000.0, 955_000.0);
        let s9 = NodeId::new(9, 0, 0).size_m();
        let bx = (sp_anchor.x / s9) as u32;
        let by = (sp_anchor.y / s9) as u32;
        let mut bridges_checked = 0usize;
        let mut abutments_found = 0usize;
        for dy in 0..3 {
            for dx in 0..3 {
                let node = NodeId::new(9, bx + dx, by + dy);
                let z = generate_zone(world, node);
                let origin = node.origin_m();
                for solid in &z.solids {
                    if solid.shape == Shape::Box
                        && solid.material == Material::Timber
                        && solid.half.x >= 20.0
                        && solid.half.y >= 2.0
                    {
                        bridges_checked += 1;
                        let center_xy = origin + DVec2::new(solid.pos.x as f64, solid.pos.y as f64);
                        for sign in [-1.0f32, 1.0f32] {
                            let local_end = Vec3::new(sign * 22.0, 0.0, 0.0);
                            let world_off = solid.rot * local_end;
                            let end_xy =
                                center_xy + DVec2::new(world_off.x as f64, world_off.y as f64);
                            let end_z = solid.pos.z + world_off.z;
                            let ground = sample_height(world, end_xy);
                            assert!(
                                (end_z - ground).abs() < 1.2,
                                "bridge end at ({:.1}, {:.1}) floating/buried: deck_z={end_z:.2} vs ground={ground:.2}",
                                end_xy.x,
                                end_xy.y
                            );
                        }
                    } else if solid.shape == Shape::Box
                        && solid.material == Material::FieldStone
                        && solid.half.z > 3.5
                    {
                        abutments_found += 1;
                    }
                }
            }
        }
        assert!(
            bridges_checked > 0,
            "expected at least one Shattered Plains bridge in 3x3 LOD 9 scan"
        );
        assert!(
            abutments_found >= bridges_checked,
            "expected anchored stone abutment plinths at bridge ends"
        );
    }

    #[test]
    fn v3_worldgen_hydrology_laits_horneater_and_vistas() {
        let Some(world) = real_world() else { return };

        // 0. Global continental hydrology verification across EVERY river in `roshar.world`!
        let hydro = verify_world_hydrology(world)
            .expect("roshar.world must satisfy ALL global hydrology invariants");
        println!("Global hydrology verified: {hydro}");
        assert!(
            hydro.total_rivers >= 300,
            "got {} rivers",
            hydro.total_rivers
        );
        assert!(
            hydro.confluences >= 20,
            "expected branching tributary confluences, got {}",
            hydro.confluences
        );
        assert!(
            hydro.ocean_mouths >= 10,
            "expected coastal ocean river mouths, got {}",
            hydro.ocean_mouths
        );
        assert!(
            hydro.purelake_mouths >= 1,
            "expected Purelake feeder rivers, got {}",
            hydro.purelake_mouths
        );
        assert!(
            hydro.count_by_strahler[3..].iter().sum::<usize>() > 5,
            "{hydro}"
        );

        // 1. Verify `find_river_lait_vista` finds a dramatic Alethi river-valley / lait!
        let t_rl = std::time::Instant::now();
        let (rl_xy, rl_z) = find_river_lait_vista(world);
        let rl_ms = t_rl.elapsed().as_secs_f64() * 1000.0;
        let rl_geo = geology::geo_sample(world, rl_xy);
        let mut rl_max_east = rl_z;
        for step_e in [90.0, 145.0, 195.0, 250.0] {
            rl_max_east = rl_max_east.max(sample_height(world, rl_xy + DVec2::new(step_e, 0.0)));
        }
        let rl_cliff_rise = rl_max_east - rl_z;
        let s10 = NodeId::new(10, 0, 0).size_m();
        let s14 = NodeId::new(MAX_LOD, 0, 0).size_m();
        let rl_z10 = generate_zone(
            world,
            NodeId::new(10, (rl_xy.x / s10) as u32, (rl_xy.y / s10) as u32),
        );
        let t_z14 = std::time::Instant::now();
        let rl_z14 = generate_zone(
            world,
            NodeId::new(MAX_LOD, (rl_xy.x / s14) as u32, (rl_xy.y / s14) as u32),
        );
        let rl_z14_ms = t_z14.elapsed().as_secs_f64() * 1000.0;

        // Scan 3x3 LOD 10 neighborhood around river-lait vista for flowing water, farmland, and solids.
        let rbx = (rl_xy.x / s10) as u32;
        let rby = (rl_xy.y / s10) as u32;
        let mut rl_water_cells = 0usize;
        let mut rl_farm_cells = 0usize;
        let mut rl_wet_cells = 0usize;
        let mut rl_solids = 0usize;
        let mut rl_flora = 0usize;
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let z = generate_zone(
                    world,
                    NodeId::new(10, (rbx as i32 + dx) as u32, (rby as i32 + dy) as u32),
                );
                rl_water_cells += z
                    .cover
                    .iter()
                    .filter(|&&g| g == Ground::PurelakeWater)
                    .count();
                rl_farm_cells += z.cover.iter().filter(|&&g| g == Ground::Farmland).count();
                rl_wet_cells += z.wetness.iter().filter(|&&w| w >= 175).count();
                rl_solids += z.solids.len();
                rl_flora += z.flora.len();
            }
        }
        println!(
            "find_river_lait_vista: ({:.1}, {:.1}, z={:.1}) in {rl_ms:.1} ms | east_cliff=+{rl_cliff_rise:.1} m | lait={:.2} | 3x3 LOD10: water={rl_water_cells}, wet={rl_wet_cells}, farm={rl_farm_cells}, solids={rl_solids}, flora={rl_flora} | LOD14={rl_z14_ms:.2} ms",
            rl_xy.x, rl_xy.y, rl_z, rl_geo.lait_shelter
        );
        assert!(
            rl_cliff_rise >= 20.0,
            "expected steep eastern protective cliff >= 20 m, got {rl_cliff_rise:.1}"
        );
        assert!(
            rl_water_cells > 10,
            "expected flowing PurelakeWater in river-lait vista, got {rl_water_cells}"
        );
        assert!(
            rl_farm_cells > 10,
            "expected terraced Farmland in river-lait vista, got {rl_farm_cells}"
        );
        assert!(
            rl_solids > 15,
            "expected village/cistern/windbreak/terrace solids, got {rl_solids}"
        );
        assert!(rl_z10.wetness.len() == (NODE_QUADS * NODE_QUADS) as usize);
        assert!(rl_z14.wetness.len() == (NODE_QUADS * NODE_QUADS) as usize);

        // 2. Verify `find_horneater_pool_vista` finds a steaming alpine volcanic caldera pool!
        let t_hp = std::time::Instant::now();
        let (hp_xy, hp_z, _) = find_horneater_pool_vista(world);
        let hp_ms = t_hp.elapsed().as_secs_f64() * 1000.0;
        let hbx = (hp_xy.x / s10) as u32;
        let hby = (hp_xy.y / s10) as u32;
        let mut hp_pool_cells = 0usize;
        let mut hp_volc_cells = 0usize;
        let mut hp_snow_cells = 0usize;
        let mut hp_flora = 0usize;
        let mut hp_min_z = f32::MAX;
        let mut hp_max_z = f32::MIN;
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let z = generate_zone(
                    world,
                    NodeId::new(10, (hbx as i32 + dx) as u32, (hby as i32 + dy) as u32),
                );
                hp_pool_cells += z
                    .cover
                    .iter()
                    .filter(|&&g| g == Ground::PurelakeWater)
                    .count();
                hp_volc_cells += z
                    .cover
                    .iter()
                    .filter(|&&g| g == Ground::VolcanicRock)
                    .count();
                hp_snow_cells += z.cover.iter().filter(|&&g| g == Ground::Snow).count();
                hp_flora += z.flora.len();
                hp_min_z = hp_min_z.min(z.min_z);
                hp_max_z = hp_max_z.max(z.max_z);
            }
        }
        let t_hp14 = std::time::Instant::now();
        let hp_z14 = generate_zone(
            world,
            NodeId::new(MAX_LOD, (hp_xy.x / s14) as u32, (hp_xy.y / s14) as u32),
        );
        let hp_z14_ms = t_hp14.elapsed().as_secs_f64() * 1000.0;
        // Verify pool center is flat leveled PurelakeWater with wetness == 255!
        let hp_g0 = geology::geo_sample(world, hp_xy);
        let hp_g1 = geology::geo_sample(world, hp_xy + DVec2::new(22.0, 14.0));
        println!(
            "find_horneater_pool_vista: ({:.1}, {:.1}, z={:.1}) in {hp_ms:.1} ms | relief={:.1} m | 3x3 LOD10: pool={hp_pool_cells}, volcanic={hp_volc_cells}, snow={hp_snow_cells}, rim_flora={hp_flora} | LOD14={hp_z14_ms:.2} ms",
            hp_xy.x,
            hp_xy.y,
            hp_z,
            hp_max_z - hp_min_z
        );
        assert_eq!(hp_g0.ground, Ground::PurelakeWater);
        assert_eq!(hp_g1.ground, Ground::PurelakeWater);
        assert!(
            (hp_g0.height - hp_g1.height).abs() < 0.05,
            "expected flat leveled geothermal pool"
        );
        assert!(
            hp_pool_cells > 40,
            "expected broad geothermal mineral pool, got {hp_pool_cells}"
        );
        assert!(
            hp_volc_cells > 40,
            "expected dark volcanic caldera walls, got {hp_volc_cells}"
        );
        assert!(
            hp_snow_cells > 20,
            "expected snow-dusted outer volcanic peaks, got {hp_snow_cells}"
        );
        assert!(
            hp_flora > 20,
            "expected warm-mist rockbud/shalebark rims at alpine altitude, got {hp_flora}"
        );
        assert!(
            hp_z14.wetness.iter().all(|&w| w == 255),
            "expected wetness=255 inside geothermal pool"
        );

        // 3. Chasm floors are damp, and dry of invented streams.
        let base = land::land(world).base().unwrap();
        let sp_probe = (0..400)
            .map(|i| DVec2::new(4_440_000.0 + i as f64 * 37.0, 955_000.0))
            .max_by(|a, b| {
                base.sample(*a, 2.0)
                    .chasm
                    .total_cmp(&base.sample(*b, 2.0).chasm)
            })
            .unwrap();
        let s11 = NodeId::new(11, 0, 0).size_m();
        let spbx = (sp_probe.x / s11) as u32;
        let spby = (sp_probe.y / s11) as u32;
        let mut chasm_stream_cells = 0usize;
        let mut wet_chasm_cells = 0usize;
        for dy in 0..3 {
            for dx in 0..3 {
                let z = generate_zone(world, NodeId::new(11, spbx + dx, spby + dy));
                for (g, &w) in z.cover.iter().zip(z.wetness.iter()) {
                    if *g == Ground::PurelakeWater && w == 255 {
                        chasm_stream_cells += 1;
                    }
                    if *g == Ground::ChasmRock && w >= 130 {
                        wet_chasm_cells += 1;
                    }
                }
            }
        }
        println!(
            "Shattered Plains chasm floor: stream_cells={chasm_stream_cells}, slick_wet_chasm_cells={wet_chasm_cells}"
        );
        assert_eq!(chasm_stream_cells, 0, "water without a river");
        assert!(wet_chasm_cells > 40, "expected damp chasm floors");

        // 4. Verify canonical Deathbend River is filled with PurelakeWater, has a 100% FLAT
        //    cross-section water surface (zero sideways tilt!), and smooth continuous `shore_sdf`!
        let db_riv = world
            .rivers
            .iter()
            .find(|r| r.name == "Deathbend River")
            .unwrap_or(&world.rivers[0]);
        let mid_i = db_riv.points.len() / 2;
        let db_raw = db_riv.points[mid_i];
        // The pack's vertices are coarse; the channel itself lies where `river_m` is smallest.
        let base = land::land(world).base().unwrap();
        let river_m = |p: &DVec2| base.sample(*p, 0.5).river_m;
        let deathbend_pt = (-600..=600)
            .flat_map(|k| {
                let d = k as f64 * 4.0;
                [db_raw + DVec2::new(d, 0.0), db_raw + DVec2::new(0.0, d)]
            })
            .min_by(|a, b| river_m(a).total_cmp(&river_m(b)))
            .unwrap();
        // Check cross-section flatness across the middle of Deathbend River!
        let seg_dir = (db_riv.points[(mid_i + 1).min(db_riv.points.len() - 1)]
            - db_riv.points[mid_i.saturating_sub(1)])
        .normalize_or_zero();
        let cross_dir = DVec2::new(-seg_dir.y, seg_dir.x);
        let g_center = geology::geo_sample(world, deathbend_pt);
        let g_left = geology::geo_sample(world, deathbend_pt + cross_dir * 12.0);
        let g_right = geology::geo_sample(world, deathbend_pt - cross_dir * 12.0);
        assert_eq!(
            g_center.ground,
            Ground::PurelakeWater,
            "Deathbend centerline must be water"
        );
        assert!(
            g_center.shore_sdf_m > 0.0,
            "Deathbend centerline must have positive shore_sdf_m"
        );
        assert!(
            (g_left.height - g_right.height).abs() < 0.05,
            "Deathbend River cross-section must be flat (0 sideways tilt): left={:.3} right={:.3}",
            g_left.height,
            g_right.height
        );

        let s9 = NodeId::new(9, 0, 0).size_m();
        let dbx = (deathbend_pt.x / s9) as u32;
        let dby = (deathbend_pt.y / s9) as u32;
        let mut river_water = 0usize;
        let mut river_shoal_wet = 0usize;
        let mut sdf_water_verts = 0usize;
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let z = generate_zone(
                    world,
                    NodeId::new(9, (dbx as i32 + dx) as u32, (dby as i32 + dy) as u32),
                );
                assert_eq!(z.shore_sdf.len(), NODE_VERTS * NODE_VERTS);
                assert_eq!(z.water_flow.len(), NODE_VERTS * NODE_VERTS);
                sdf_water_verts += z.shore_sdf.iter().filter(|&&s| s > 128).count();
                for (g, &w) in z.cover.iter().zip(z.wetness.iter()) {
                    if *g == Ground::PurelakeWater && w == 255 {
                        river_water += 1;
                    } else if w >= 140 {
                        river_shoal_wet += 1;
                    }
                }
            }
        }
        println!(
            "Deathbend River 3x3 LOD 9: water_cells={river_water}, wet_bank_cells={river_shoal_wet}, sdf_water_verts={sdf_water_verts}, water_flow={:.3}",
            g_center.water_flow
        );
        assert!(
            river_water > 20,
            "expected Deathbend River genuinely filled with PurelakeWater"
        );
        assert!(
            sdf_water_verts > 20,
            "expected positive shore_sdf vertices inside Deathbend River"
        );
        assert!(
            river_shoal_wet > 15,
            "expected damp banks along Deathbend River"
        );
        assert!(
            find_river_confluence_vista(world).is_some(),
            "expected scenic verified Strahler confluence vista"
        );

        // 6. Verify roadside StormlightGlass storm-shelter waystations along Alethi Royal Highway!
        let hwy = world
            .roads
            .iter()
            .find(|r| r.name.contains("Alethi Royal Highway"))
            .expect("expected Alethi Royal Highway");
        let mut stormlight_slits = 0usize;
        for p in hwy.points.iter().step_by(hwy.points.len() / 60 + 1) {
            let node = NodeId::new(9, (p.x / s9) as u32, (p.y / s9) as u32);
            let (solids, _) = objects::objects_in_node(world, node);
            stormlight_slits += solids
                .iter()
                .filter(|s| s.material == Material::StormlightGlass)
                .count();
        }
        println!("Alethi Royal Highway: StormlightGlass waystation lanterns={stormlight_slits}");
        assert!(
            stormlight_slits > 0,
            "expected roadside storm-shelter waystations with StormlightGlass lanterns"
        );

        // 7. Regression check #1: ZERO village dwellings flooded in river/creek water at `find_river_lait_vista`!
        let mut dwellings_checked = 0usize;
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let nid = NodeId::new(10, (rbx as i32 + dx) as u32, (rby as i32 + dy) as u32);
                let z = generate_zone(world, nid);
                let orig = nid.origin_m();
                for s in &z.solids {
                    if s.material == Material::Facade && s.half.x >= 3.0 {
                        dwellings_checked += 1;
                        let wp = orig + DVec2::new(s.pos.x as f64, s.pos.y as f64);
                        let g = geology::geo_sample(world, wp);
                        assert!(
                            !g.is_water && g.ground != Ground::PurelakeWater,
                            "village dwelling at ({:.1}, {:.1}) sits in water!",
                            wp.x,
                            wp.y
                        );
                    }
                }
            }
        }
        assert!(
            dwellings_checked > 0,
            "expected dry village dwellings around river-lait vista"
        );

        // 8. Regression check #2 (`07_kholinar`): ZERO procedural creek water slicing through Kholinar's plaza!
        let kholinar_xy = DVec2::new(4_108_288.0, 1_699_840.0);
        let kbx = (kholinar_xy.x / s10) as u32;
        let kby = (kholinar_xy.y / s10) as u32;
        let mut kholinar_water = 0usize;
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let z = generate_zone(
                    world,
                    NodeId::new(10, (kbx as i32 + dx) as u32, (kby as i32 + dy) as u32),
                );
                kholinar_water += z
                    .cover
                    .iter()
                    .filter(|&&g| g == Ground::PurelakeWater)
                    .count();
            }
        }
        println!("Kholinar 3x3 LOD 10 plaza water cells: {kholinar_water}");
        assert_eq!(
            kholinar_water, 0,
            "expected zero procedural creek gullies inside Kholinar's plaza"
        );

        // 9. Regression check #3 (`05` & `16` Alethi Warcamps): flat dry staging plateau (0 water,
        //    no 35 m sunken pit or perched chasm-stream wall), blazing StormlightGlass & hardy Rockbuds!
        let wc_xy = DVec2::new(4_362_240.0, 970_752.0);
        let wbx = (wc_xy.x / s10) as u32;
        let wby = (wc_xy.y / s10) as u32;
        let mut wc_stormlight = 0usize;
        let mut wc_flora = 0usize;
        let mut wc_water_cells = 0usize;
        let mut wc_sdf_water = 0usize;
        let mut wc_min_z = f32::MAX;
        let mut wc_max_z = f32::MIN;
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let nid = NodeId::new(10, (wbx as i32 + dx) as u32, (wby as i32 + dy) as u32);
                let z = generate_zone(world, nid);
                let orig = nid.origin_m();
                let step = nid.size_m() / NODE_QUADS as f64;
                wc_stormlight += z
                    .solids
                    .iter()
                    .filter(|s| s.material == Material::StormlightGlass)
                    .count();
                wc_flora += z.flora.len();
                for cy in 0..NODE_QUADS as usize {
                    for cx in 0..NODE_QUADS as usize {
                        let p =
                            orig + DVec2::new((cx as f64 + 0.5) * step, (cy as f64 + 0.5) * step);
                        if p.distance(wc_xy) < 260.0
                            && z.cover[cy * NODE_QUADS as usize + cx] == Ground::PurelakeWater
                        {
                            wc_water_cells += 1;
                        }
                    }
                }
                for vy in 0..NODE_VERTS {
                    for vx in 0..NODE_VERTS {
                        let p = orig + DVec2::new(vx as f64 * step, vy as f64 * step);
                        if p.distance(wc_xy) < 240.0 {
                            let idx = vy * NODE_VERTS + vx;
                            if z.shore_sdf[idx] > 128 {
                                wc_sdf_water += 1;
                            }
                            wc_min_z = wc_min_z.min(z.heights[idx]);
                            wc_max_z = wc_max_z.max(z.heights[idx]);
                        }
                    }
                }
            }
        }
        println!(
            "Alethi Warcamps 3x3 LOD 10: z={wc_min_z:.1}..{wc_max_z:.1} m (relief {:.1} m), water={wc_water_cells}, sdf_water={wc_sdf_water}, StormlightGlass={wc_stormlight}, perimeter_flora={wc_flora}",
            wc_max_z - wc_min_z
        );
        assert_eq!(
            wc_water_cells, 0,
            "expected 0 water cells inside Alethi Warcamp courtyard"
        );
        assert_eq!(
            wc_sdf_water, 0,
            "expected 0 positive shore_sdf verts inside Alethi Warcamp courtyard"
        );
        assert!(
            wc_max_z - wc_min_z < 14.0,
            "expected flat Alethi Warcamp staging plateau (relief < 14 m), got {:.1} m ({wc_min_z:.1}..{wc_max_z:.1})",
            wc_max_z - wc_min_z
        );
        assert!(
            wc_stormlight >= 20,
            "expected glowing StormlightGlass windows & lantern posts in Warcamp, got {wc_stormlight}"
        );
        assert!(
            wc_flora >= 15,
            "expected hardy Rockbud clusters along Warcamp rocky edges, got {wc_flora}"
        );

        // 10. Regression check #4 (`14_river_valley_lait`): river sits cleanly BELOW village (zero perched shelf!).
        let mut rl_max_water_z = f32::MIN;
        for dy_p in [-210.0, -140.0, -70.0, 0.0, 70.0, 140.0, 210.0] {
            for dx_p in [-240.0, -170.0, -100.0, -45.0, 45.0, 110.0] {
                let p = rl_xy + DVec2::new(dx_p, dy_p);
                let gp = geology::geo_sample(world, p);
                if gp.ground == Ground::PurelakeWater {
                    rl_max_water_z = rl_max_water_z.max(gp.height);
                }
            }
        }
        assert!(
            rl_max_water_z <= rl_z - 1.0,
            "river-lait water ({rl_max_water_z:.2} m) must sit cleanly below village ({rl_z:.2} m)!"
        );

        // 11. Regression check #5: The Purelake is strictly landlocked (Marabethia separates it from the Reshi Sea)!
        let cw = (REGION_COLS * LOD0_COVER_SIDE) as usize;
        let ch = (REGION_ROWS * LOD0_COVER_SIDE) as usize;
        let cell_at = |gx: usize, gy: usize| -> (Ground, Biome) {
            let rx = gx / LOD0_COVER_SIDE as usize;
            let ry = gy / LOD0_COVER_SIDE as usize;
            let lx = gx % LOD0_COVER_SIDE as usize;
            let ly = gy % LOD0_COVER_SIDE as usize;
            let reg = &world.regions[ry * REGION_COLS as usize + rx];
            let idx = ly * LOD0_COVER_SIDE as usize + lx;
            (reg.cover[idx], reg.biomes[idx])
        };
        let mut purelake_cells = 0usize;
        let mut ocean_contacts = 0usize;
        for gy in 0..ch {
            for gx in 0..cw {
                let (g, b) = cell_at(gx, gy);
                if g == Ground::PurelakeWater || b == Biome::Purelake {
                    purelake_cells += 1;
                    for (dx, dy) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                        let nx = gx as isize + dx;
                        let ny = gy as isize + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < cw && (ny as usize) < ch {
                            let (ng, nb) = cell_at(nx as usize, ny as usize);
                            if ng == Ground::Ocean || nb == Biome::Ocean {
                                ocean_contacts += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(
            purelake_cells > 1_000,
            "expected substantial Purelake basin, got {purelake_cells}"
        );
        assert_eq!(
            ocean_contacts, 0,
            "The Purelake must be strictly landlocked (separated from the Reshi Sea by Marabethia), found {ocean_contacts} ocean contacts!"
        );
    }
}
