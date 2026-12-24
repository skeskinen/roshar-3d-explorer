//! Verification camera presets spanning orbital Roshar down to ground-level
//! shepherd huts, warcamps, iconic cities, and approaching Highstorms.
//!
//! Coordinates are resolved dynamically from the loaded `WorldPack` (settlements,
//! nations, landmarks, and `roshar_gen::sample_height`) so camera framing stays
//! accurate as cartography and elevation are refined.

use anyhow::{Context, Result, bail};
use glam::{DVec2, DVec3, Vec3};
use roshar_gen::camera_ground_z as ground_z;
use roshar_pack::{
    Biome, FloraSpecies, Ground, MacroLandmark, Material, NODE_QUADS, NodeId, REGION_COLS,
    REGION_ROWS, REGION_SIZE_M, Settlement, SettlementKind, Shape, SpotOverride, WORLD_HEIGHT_M,
    WORLD_WIDTH_M, WorldPack,
};
use roshar_render::{View, Weather, figures::Figure};

use crate::people;

#[derive(Clone, Debug)]
pub struct ShotSpec {
    pub name: &'static str,
    pub filename: &'static str,
    pub description: &'static str,
    pub view: View,
    pub weather: Weather,
    pub figures: Vec<Figure>,
}

pub const PRESET_NAMES: &[&str] = &[
    "orbital_roshar",
    "regional_east",
    "zoom_shattered_plains_high",
    "zoom_shattered_plains_chasm",
    "alethi_warcamp_ground",
    "urithiru",
    "kholinar",
    "purelake",
    "shinovar",
    "wilderness_shepherd_hut",
    "highstorm",
    "closeup_chasm_rim",
    "closeup_shinovar_forest",
    "river_valley_lait",
    "horneater_peaks",
    "highstorm_warcamp",
    "river_confluence",
    "kharbranth_port",
    "thaylen_city_bay",
    "yeddaw_trenches",
    "azimir_oathgate_dome",
    "akinah_rosette",
    "reshi_taina",
    "iri_kasitor",
    "rathalas_rift",
    "nightwatcher_valley",
    "narak_plateaus",
    "frostlands_crypts",
    "mountain_range",
    "foothills_to_plain",
    "shattered_plains_3km",
    "storm_scoured_slope",
    "tower_lowlands_eye",
    "triax_10km",
    "impossible_falls",
    "rall_elorim",
    "chasm_floor",
    "valley_trail",
    "lineup",
    "tarnbacks",
];

pub fn all_presets(world: &WorldPack, aspect: f32, time: f32) -> Vec<ShotSpec> {
    PRESET_NAMES
        .iter()
        .map(|name| build_preset(world, name, aspect, time).expect("known preset name"))
        .collect()
}

pub fn build_preset(world: &WorldPack, name: &str, aspect: f32, time: f32) -> Result<ShotSpec> {
    let norm = name
        .trim()
        .to_lowercase()
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == '_')
        .trim_end_matches(".png")
        .to_owned();

    match norm.as_str() {
        "orbital_roshar" | "orbital" => Ok(preset_orbital(aspect, time)),
        "regional_east" | "east" => Ok(preset_regional_east(world, aspect, time)),
        "zoom_shattered_plains_high" | "shattered_plains_high" | "sp_high" => {
            Ok(preset_shattered_plains_high(world, aspect, time))
        }
        "zoom_shattered_plains_chasm" | "shattered_plains_chasm" | "sp_chasm" | "chasm" => {
            Ok(preset_shattered_plains_chasm(world, aspect, time))
        }
        "alethi_warcamp_ground" | "warcamp" | "warcamp_ground" => {
            Ok(preset_alethi_warcamp(world, aspect, time))
        }
        "urithiru" => Ok(preset_urithiru(world, aspect, time)),
        "kholinar" => Ok(preset_kholinar(world, aspect, time)),
        "impossible_falls" => preset_impossible_falls(world, aspect, time),
        "purelake" => Ok(preset_purelake(world, aspect, time)),
        "shinovar" => Ok(preset_shinovar(world, aspect, time)),
        "wilderness_shepherd_hut" | "shepherd_hut" | "shepherd" => {
            Ok(preset_wilderness_shepherd_hut(world, aspect, time))
        }
        "highstorm" => Ok(preset_highstorm(world, aspect, time)),
        "closeup_chasm_rim" | "chasm_rim" | "rim" => {
            Ok(preset_closeup_chasm_rim(world, aspect, time))
        }
        "closeup_shinovar_forest" | "shinovar_forest" | "shin_forest" => {
            Ok(preset_closeup_shinovar_forest(world, aspect, time))
        }
        "river_valley_lait" | "river_lait" | "lait" => {
            Ok(preset_river_valley_lait(world, aspect, time))
        }
        "horneater_peaks" | "horneater" | "caldera" => {
            Ok(preset_horneater_peaks(world, aspect, time))
        }
        "highstorm_warcamp" | "warcamp_highstorm" | "highstorm_impact" => {
            Ok(preset_highstorm_warcamp(world, aspect, time))
        }
        "river_confluence" | "confluence" => Ok(preset_river_confluence(world, aspect, time)),
        "kharbranth_port" | "kharbranth" => Ok(preset_kharbranth_port(world, aspect, time)),
        "thaylen_city_bay" | "thaylen_city" | "thaylen" => {
            Ok(preset_thaylen_city_bay(world, aspect, time))
        }
        "valley_trail" => Ok(preset_valley_trail(world, aspect, time)),
        "lineup" => Ok(people::lineup(world, aspect, time)),
        "tarnbacks" => Ok(preset_tarnbacks(world, aspect, time)),
        "chasm_floor" => preset_chasm_floor(world, aspect, time),
        "rall_elorim" => Ok(preset_rall_elorim(world, aspect, time)),
        "yeddaw_trenches" | "yeddaw" => Ok(preset_yeddaw_trenches(world, aspect, time)),
        "azimir_oathgate_dome" | "azimir" => Ok(preset_azimir_oathgate_dome(world, aspect, time)),
        "akinah_rosette" | "akinah" => Ok(preset_akinah_rosette(world, aspect, time)),
        "reshi_taina" | "taina" | "reshi" | "relu_na" => {
            Ok(preset_reshi_taina(world, aspect, time))
        }
        "iri_kasitor" | "kasitor" | "iri" => Ok(preset_iri_kasitor(world, aspect, time)),
        "rathalas_rift" | "rathalas" | "rift" => Ok(preset_rathalas_rift(world, aspect, time)),
        "nightwatcher_valley" | "nightwatcher" | "the_valley" => {
            Ok(preset_nightwatcher_valley(aspect, time))
        }
        "narak_plateaus" | "narak" | "stormseat" => Ok(preset_narak_plateaus(world, aspect, time)),
        "frostlands_crypts" | "frostlands" | "shallow_crypts" => {
            Ok(preset_frostlands_crypts(world, aspect, time))
        }
        "mountain_range"
        | "foothills_to_plain"
        | "shattered_plains_3km"
        | "storm_scoured_slope"
        | "tower_lowlands_eye"
        | "triax_10km" => Ok(preset_terrain(world, &norm, aspect, time)),
        _ => bail!(
            "unknown preset '{name}'. Available presets: {}",
            PRESET_NAMES.join(", ")
        ),
    }
}

pub fn look_at_view(eye: DVec3, target: DVec3, fov_deg: f32, aspect: f32, time: f32) -> View {
    let d = target - eye;
    let horiz = (d.x * d.x + d.y * d.y).sqrt();
    let yaw = d.y.atan2(d.x) as f32;
    let pitch = d.z.atan2(horiz).clamp(-1.54, 1.54) as f32;
    View {
        eye,
        yaw,
        pitch,
        fov: fov_deg.to_radians(),
        aspect,
        time,
    }
}

fn find_settlement<'a>(world: &'a WorldPack, needle: &str) -> Option<&'a Settlement> {
    let n = needle.to_lowercase();
    world
        .settlements
        .iter()
        .find(|s| s.name.to_lowercase().contains(&n))
}

fn find_settlement_kind(world: &WorldPack, kind: SettlementKind) -> Option<&Settlement> {
    world.settlements.iter().find(|s| s.kind == kind)
}

fn find_nation_center(world: &WorldPack, needle: &str) -> Option<DVec2> {
    let n = needle.to_lowercase();
    world
        .nations
        .iter()
        .find(|m| m.slug.to_lowercase().contains(&n) || m.name.to_lowercase().contains(&n))
        .map(|m| m.center)
}

fn find_biome_center(world: &WorldPack, biome: Biome) -> Option<DVec2> {
    world
        .nations
        .iter()
        .find(|m| m.primary_biome == biome)
        .map(|m| m.center)
}

fn find_landmark<'a>(world: &'a WorldPack, needle: &str) -> Option<&'a MacroLandmark> {
    let n = needle.to_lowercase();
    world
        .landmarks
        .iter()
        .find(|l| l.name.to_lowercase().contains(&n))
}

fn find_spot<'a>(world: &'a WorldPack, needle: &str) -> Option<&'a SpotOverride> {
    let n = needle.to_lowercase();
    world
        .spots
        .iter()
        .find(|s| s.name.to_lowercase().contains(&n))
}

/// Views of the land itself: eye and target in kilometres, each with a height above the ground.
fn preset_terrain(world: &WorldPack, name: &str, aspect: f32, time: f32) -> ShotSpec {
    let (_, narak) = shattered_plains_anchor(world);
    let km = |x: f64, y: f64| DVec2::new(x, y) * 1e3;
    let (name, filename, description, eye, target, fov) = match name {
        "mountain_range" => (
            "mountain_range",
            "29_mountain_range.png",
            "Among the high Horneater Peaks, looking west to the summits of the range",
            (km(3_492.0, 1_519.0), 500.0),
            (km(3_474.0, 1_541.0), 0.0),
            50.0,
        ),
        "foothills_to_plain" => (
            "foothills_to_plain",
            "30_foothills_to_plain.png",
            "Hills south-west of Kholinar running out onto the Alethi plain",
            (km(3_985.0, 1_612.0), 900.0),
            (km(4_010.0, 1_660.0), 0.0),
            54.0,
        ),
        "shattered_plains_3km" => (
            "shattered_plains_3km",
            "31_shattered_plains_3km.png",
            "Heart of the Shattered Plains from 3 km altitude",
            (narak + km(-9.0, -8.0), 3_000.0),
            (narak + km(-3.5, -3.0), 0.0),
            56.0,
        ),
        "tower_lowlands_eye" => (
            "tower_lowlands_eye",
            "33_tower_lowlands_eye.png",
            "At eye height 196 km south-east of Urithiru, looking back to the Tower Mountains",
            (km(2_559.3, 1_118.9), 1.8),
            (km(2_545.0, 1_133.0), 60.0),
            60.0,
        ),
        "triax_10km" => (
            "triax_10km",
            "34_triax_10km.png",
            "Tu Bayla and Triax from 10.5 km altitude, heading 206",
            (km(2_739.5, 1_536.0), 10_500.0),
            (km(2_739.5 - 21.9, 1_536.0 - 44.9), 0.0),
            60.0,
        ),
        _ => (
            "storm_scoured_slope",
            "32_storm_scoured_slope.png",
            "Storm-facing eastern slope of the Unclaimed Hills, seen from the windward plain",
            (km(4_829.0, 1_414.0), 900.0),
            (km(4_796.0, 1_419.0), -200.0),
            50.0,
        ),
    };
    let at = |(p, up): (DVec2, f64)| p.extend(ground_z(world, p) + up);
    ShotSpec {
        name,
        filename,
        description,
        view: look_at_view(at(eye), at(target), fov, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

/// Sample a local neighborhood to find the high plateau surface (avoids spawning inside a deep chasm).
fn plateau_z(world: &WorldPack, center: DVec2, radius: f64) -> f64 {
    let mut best = ground_z(world, center);
    for dy in -2..=2 {
        for dx in -2..=2 {
            let p = center + DVec2::new(dx as f64 * radius * 0.5, dy as f64 * radius * 0.5);
            best = best.max(ground_z(world, p));
        }
    }
    best
}

fn preset_orbital(aspect: f32, time: f32) -> ShotSpec {
    // Frame all 240 regions (5,242.88 km x 3,145.73 km) from ~3,200 km orbital altitude.
    let center = DVec3::new(WORLD_WIDTH_M * 0.5, WORLD_HEIGHT_M * 0.5, 0.0);
    let eye = DVec3::new(
        WORLD_WIDTH_M * 0.5,
        WORLD_HEIGHT_M * 0.5 - 480_000.0,
        3_250_000.0,
    );
    ShotSpec {
        name: "orbital_roshar",
        filename: "01_orbital_roshar.png",
        description: "Super high orbital view (~3,250 km) showing all 240 regions of Roshar",
        view: look_at_view(eye, center, 54.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_regional_east(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // High regional view (~480 km) over Alethkar, Shattered Plains, Unclaimed Hills, Frostlands, Tarat Sea.
    let sp = find_nation_center(world, "shattered")
        .or_else(|| find_biome_center(world, Biome::ShatteredPlains))
        .unwrap_or(DVec2::new(WORLD_WIDTH_M * 0.77, WORLD_HEIGHT_M * 0.36));
    let alethkar = find_nation_center(world, "alethkar")
        .or_else(|| find_biome_center(world, Biome::AlethiHeartland))
        .unwrap_or(DVec2::new(WORLD_WIDTH_M * 0.71, WORLD_HEIGHT_M * 0.54));
    let target_xy = (sp + alethkar) * 0.5 + DVec2::new(-40_000.0, -40_000.0);
    let target = DVec3::new(target_xy.x, target_xy.y, 200.0);
    let eye = DVec3::new(target_xy.x - 240_000.0, target_xy.y - 440_000.0, 480_000.0);
    ShotSpec {
        name: "regional_east",
        filename: "02_regional_east.png",
        description: "High regional view (~480 km) over eastern Roshar, Alethkar, and Shattered Plains",
        view: look_at_view(eye, target, 58.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn shattered_plains_anchor(world: &WorldPack) -> (DVec2, DVec2) {
    let narak = find_settlement(world, "narak")
        .or_else(|| find_settlement(world, "stormseat"))
        .map(|s| s.pos)
        .or_else(|| find_nation_center(world, "shattered"))
        .or_else(|| find_biome_center(world, Biome::ShatteredPlains))
        .unwrap_or(DVec2::new(WORLD_WIDTH_M * 0.78, WORLD_HEIGHT_M * 0.36));

    let warcamp = find_settlement_kind(world, SettlementKind::Warcamp)
        .or_else(|| find_settlement(world, "warcamp"))
        .map(|s| s.pos)
        .unwrap_or(narak + DVec2::new(-32_000.0, 12_000.0));

    (warcamp, narak)
}

fn preset_shattered_plains_high(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // ~35 km altitude over Shattered Plains & Alethi Warcamps so the fractured chasm grid emerges.
    let (warcamp, narak) = shattered_plains_anchor(world);
    let mid = warcamp.lerp(narak, 0.25);
    let z = ground_z(world, mid);
    let target = DVec3::new(mid.x + 8_000.0, mid.y - 2_000.0, z);
    let eye = DVec3::new(warcamp.x - 18_000.0, warcamp.y - 26_000.0, z + 35_000.0);
    ShotSpec {
        name: "zoom_shattered_plains_high",
        filename: "03_zoom_shattered_plains_high.png",
        description: "~35 km altitude over Shattered Plains & Alethi Warcamps",
        view: look_at_view(eye, target, 54.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_shattered_plains_chasm(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // ~250 m altitude flying right over Shattered Plains plateaus, chasms, bridges, and rockbuds.
    let (warcamp, narak) = shattered_plains_anchor(world);
    // Aim over the chasm-split plateaus just east of the Warcamps (toward Narak).
    let dir = (narak - warcamp).normalize_or_zero();
    let anchor = if warcamp.distance(narak) > 4_000.0 {
        warcamp + dir * 9_000.0
    } else {
        narak + DVec2::new(-2_000.0, 1_000.0)
    };
    let pz = plateau_z(world, anchor, 180.0);
    let target = DVec3::new(anchor.x + 480.0, anchor.y + 120.0, pz - 20.0);
    let eye = DVec3::new(anchor.x - 320.0, anchor.y - 240.0, pz + 250.0);
    ShotSpec {
        name: "zoom_shattered_plains_chasm",
        filename: "04_zoom_shattered_plains_chasm.png",
        description: "~250 m low flyover of Shattered Plains plateaus, chasms, and rockbuds",
        view: look_at_view(eye, target, 58.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_alethi_warcamp(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Over the eastern gate of a warcamp: the crater, rows of barracks and the palace on its hill.
    let (warcamp, _) = shattered_plains_anchor(world);
    let tz = ground_z(world, warcamp);
    let eye_xy = warcamp + DVec2::new(560.0, -190.0);
    let ez = tz + 105.0;
    let eye = DVec3::new(eye_xy.x, eye_xy.y, ez);
    let target = DVec3::new(warcamp.x - 60.0, warcamp.y + 60.0, tz - 10.0);
    ShotSpec {
        name: "alethi_warcamp_ground",
        filename: "05_alethi_warcamp_ground.png",
        description: "Over the gate of a warcamp in its crater",
        view: look_at_view(eye, target, 58.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_urithiru(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Across the plaza and its ten Oathgates to the tower between its ridges.
    let base = find_landmark(world, "urithiru")
        .map(|lm| lm.pos)
        .unwrap_or(DVec3::new(2_420_736.0, 1_257_472.0, 4_000.0));
    let eye = base + DVec3::new(-1_610.0, -720.0, 330.0);
    let target = base + DVec3::new(-120.0, 10.0, 260.0);

    ShotSpec {
        name: "urithiru",
        filename: "06_urithiru.png",
        description: "Urithiru over its plaza: ten tiers, ten Oathgates, and the ridges behind",
        view: look_at_view(eye, target, 50.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_kholinar(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // View over Kholinar, Windblades, Royal Palace, Oathgate & Alethi farmlands/roads.
    let kholinar = find_settlement(world, "kholinar")
        .map(|s| s.pos)
        .or_else(|| find_nation_center(world, "alethkar"))
        .unwrap_or(DVec2::new(WORLD_WIDTH_M * 0.71, WORLD_HEIGHT_M * 0.58));
    let tz = ground_z(world, kholinar);
    let eye_xy = kholinar + DVec2::new(-820.0, -1_020.0);
    let ez = ground_z(world, eye_xy).max(tz) + 330.0;
    let target = DVec3::new(kholinar.x + 20.0, kholinar.y - 40.0, tz + 10.0);
    ShotSpec {
        name: "kholinar",
        filename: "07_kholinar.png",
        description: "View over Kholinar, windblades, Oathgate, roads, and Alethi farmlands",
        view: look_at_view(
            DVec3::new(eye_xy.x, eye_xy.y, ez),
            target,
            54.0,
            aspect,
            time,
        ),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_impossible_falls(world: &WorldPack, aspect: f32, time: f32) -> Result<ShotSpec> {
    let spot = (world.spots.iter())
        .find(|s| s.name == "Impossible Falls")
        .context("no Impossible Falls in this world")?;
    // The one place where the end of the channel meets the brink of the fall; see
    // `world/spots/kholinar.toml`.
    let eye = spot.center + DVec2::new(0.0, -72.0);
    let z = ground_z(world, spot.center);
    Ok(ShotSpec {
        name: "impossible_falls",
        filename: "35_impossible_falls.png",
        description: "The Impossible Falls of Kholinar from their viewing terrace",
        view: look_at_view(
            eye.extend(z + 18.4),
            DVec3::new(spot.center.x, spot.center.y - 12.0, z + 5.5),
            46.0,
            aspect,
            time,
        ),
        weather: Weather::default(),
        figures: Vec::new(),
    })
}

fn preset_purelake(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Low, evocative water-level view of Fu Abra's rockbud-domed dwellings perched on submerged blocks,
    // moored timber rafts, slender fishing weir poles, eastern stone storm-crevice walls & turquoise reflections.
    let village = find_settlement(world, "fu abra")
        .or_else(|| find_settlement_kind(world, SettlementKind::PurelakeStiltVillage))
        .or_else(|| find_settlement(world, "purelake"))
        .map(|s| s.pos)
        .or_else(|| find_spot(world, "purelake").map(|s| s.center))
        .or_else(|| find_biome_center(world, Biome::Purelake))
        .unwrap_or(DVec2::new(2_281_472.0, 1_691_648.0));
    let tz = ground_z(world, village);
    let eye_xy = village + DVec2::new(-108.0, -92.0);
    let ez = (ground_z(world, eye_xy) + 14.0).max(tz + 19.0);
    let target = DVec3::new(village.x + 18.0, village.y + 8.0, tz + 3.5);
    ShotSpec {
        name: "purelake",
        filename: "08_purelake.png",
        description: "Low water-level view of Fu Abra rockbud-domed dwellings, moored rafts, and turquoise Purelake reflections",
        view: look_at_view(
            DVec3::new(eye_xy.x, eye_xy.y, ez),
            target,
            56.0,
            aspect,
            time,
        ),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_shinovar(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Lush Shinovar farming valley & Ayabiza's painted clay-and-timber cottages, wooden plank
    // paving, and ShinOak fruit orchards framed by rolling green ShinGrass hills (away from the
    // austere bare-stone hilltop monastery!).
    let ayabiza = find_spot(world, "ayabiza")
        .map(|s| s.center)
        .or_else(|| find_settlement(world, "ayabiza").map(|s| s.pos))
        .or_else(|| find_nation_center(world, "shinovar"))
        .or_else(|| find_biome_center(world, Biome::Shinovar))
        .unwrap_or(DVec2::new(1_008_904.0, 1_903_948.0));
    let tz = ground_z(world, ayabiza);
    let eye_xy = ayabiza + DVec2::new(225.0, -235.0);
    let eye = safe_eye(world, eye_xy, tz + 54.0, 32.0);
    let target = DVec3::new(ayabiza.x - 15.0, ayabiza.y + 20.0, tz + 14.0);
    ShotSpec {
        name: "shinovar",
        filename: "09_shinovar.png",
        description: "Lush green Shinovar valley, Ayabiza clay-and-timber cottages, wooden market square, and ShinOak orchards",
        view: look_at_view(eye, target, 56.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

/// Locate a real procedural wilderness shepherd's hut (far from canonical cities) via
/// `roshar_gen::find_nearest_shepherd_hut`.
fn find_wilderness_shepherd_hut(world: &WorldPack) -> Option<(DVec2, f64)> {
    // Prefer Alethkar rural countryside / Frostlands / Veden highlands so we see iconic
    // Roshar rockbuds, shalebark, east-sloped storm hut, chull pen, and cleared footpath!
    let anchors: [Option<DVec2>; 4] = [
        Some(DVec2::new(3_950_000.0, 1_550_000.0)),
        find_nation_center(world, "frostlands"),
        find_nation_center(world, "jah keved"),
        find_nation_center(world, "alethkar").map(|p| p + DVec2::new(-80_000.0, -70_000.0)),
    ];

    for near in anchors.into_iter().flatten() {
        if let Some((xy, z)) = roshar_gen::find_nearest_shepherd_hut(world, near, 8_000.0) {
            return Some((xy, z as f64));
        }
    }

    find_settlement_kind(world, SettlementKind::ShepherdHut)
        .map(|s| (s.pos, ground_z(world, s.pos)))
}

fn preset_wilderness_shepherd_hut(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Ground/low view (~25 m) of a procedural wilderness shepherd's hut, chull pen, footpath, and rockbuds.
    let (hut_xy, tz) = find_wilderness_shepherd_hut(world).unwrap_or_else(|| {
        let fallback = find_nation_center(world, "frostlands")
            .or_else(|| find_nation_center(world, "alethkar"))
            .unwrap_or(DVec2::new(WORLD_WIDTH_M * 0.68, WORLD_HEIGHT_M * 0.44));
        (fallback, ground_z(world, fallback))
    });

    let eye_xy = hut_xy + DVec2::new(-52.0, -48.0);
    let ez = ground_z(world, eye_xy).max(tz) + 22.0;
    let target = DVec3::new(hut_xy.x + 2.0, hut_xy.y + 2.0, tz + 3.0);

    ShotSpec {
        name: "wilderness_shepherd_hut",
        filename: "10_wilderness_shepherd_hut.png",
        description: "~25 m low view of a wilderness shepherd's hut, chull pen, and Roshar flora",
        view: look_at_view(
            DVec3::new(eye_xy.x, eye_xy.y, ez),
            target,
            56.0,
            aspect,
            time,
        ),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_highstorm(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Dramatic approaching Highstorm stormwall from the east over eastern Roshar!
    let (warcamp, narak) = shattered_plains_anchor(world);
    let anchor = warcamp.lerp(narak, 0.25);
    let tz = plateau_z(world, anchor, 120.0);
    let eye = DVec3::new(anchor.x - 180.0, anchor.y - 60.0, tz + 140.0);
    // Look EAST (+X) directly into the oncoming Highstorm wall!
    let view = View {
        eye,
        yaw: 0.05,
        pitch: -0.09,
        fov: 60.0_f32.to_radians(),
        aspect,
        time,
    };
    ShotSpec {
        name: "highstorm",
        filename: "11_highstorm.png",
        description: "Approaching Highstorm stormwall with lightning over eastern Roshar",
        view,
        weather: Weather::highstorm(),
        figures: Vec::new(),
    }
}

fn node_at(lod: u8, xy: DVec2) -> NodeId {
    let s = REGION_SIZE_M / (1u64 << lod) as f64;
    let max_x = (REGION_COLS << lod) - 1;
    let max_y = (REGION_ROWS << lod) - 1;
    let x = ((xy.x / s).floor() as i64).clamp(0, max_x as i64) as u32;
    let y = ((xy.y / s).floor() as i64).clamp(0, max_y as i64) as u32;
    NodeId::new(lod, x, y)
}

/// Locate a real Shattered Plains wooden chasm bridge spanning a sheer ~50 m chasm and pick a
/// sunlit plateau-rim vantage looking diagonally across the cliff wall, bridge, and neighboring plateaus.
fn find_chasm_bridge_rim(world: &WorldPack, anchor: DVec2) -> Option<(DVec3, DVec3)> {
    let center_node = node_at(9, anchor);
    let max_x = (REGION_COLS << 9) - 1;
    let max_y = (REGION_ROWS << 9) - 1;
    // Sun comes from SE (+0.58, -0.46), so cliff walls facing +X/-Y are directly sunlit.
    let sun_xy = DVec2::new(0.58, -0.46).normalize();

    let mut best: Option<(f64, DVec3, DVec3)> = None;

    for dy in -1i64..=1 {
        for dx in -1i64..=1 {
            let nx = (center_node.x as i64 + dx).clamp(0, max_x as i64) as u32;
            let ny = (center_node.y as i64 + dy).clamp(0, max_y as i64) as u32;
            let node = NodeId::new(9, nx, ny);
            let (solids, _) = roshar_gen::objects_in_node(world, node);
            let origin = node.origin_m();

            for solid in &solids {
                if solid.material != Material::Timber
                    || solid.shape != Shape::Box
                    || solid.half.x < 18.0
                    || solid.half.y > 3.5
                {
                    continue;
                }
                let bridge_xy = origin + DVec2::new(solid.pos.x as f64, solid.pos.y as f64);
                let deck_z = solid.pos.z as f64;
                let floor_z = ground_z(world, bridge_xy);
                let drop = deck_z - floor_z;
                if drop < 28.0 {
                    continue;
                }

                let span_v = (solid.rot * Vec3::X).truncate();
                let span_dir = DVec2::new(span_v.x as f64, span_v.y as f64).normalize_or_zero();
                if span_dir.length_squared() < 0.5 {
                    continue;
                }
                let chasm_dir = DVec2::new(-span_dir.y, span_dir.x);

                // Try all 4 diagonal plateau-rim corners beside the bridge ends.
                for side in [-1.0_f64, 1.0] {
                    for along in [-1.0_f64, 1.0] {
                        let half = solid.half.x as f64;
                        for (back_d, shift_d) in
                            [(half + 4.0, 28.0), (half + 8.0, 34.0), (half, 24.0)]
                        {
                            let eye_xy = bridge_xy
                                + span_dir * (side * back_d)
                                + chasm_dir * (along * shift_d);
                            let eye_ground = ground_z(world, eye_xy);
                            // Must stand firmly on the high plateau top, not down inside a chasm!
                            if eye_ground < deck_z - 3.5 {
                                continue;
                            }
                            let rim_stable = [
                                DVec2::new(3.5, 0.0),
                                DVec2::new(-3.5, 0.0),
                                DVec2::new(0.0, 3.5),
                                DVec2::new(0.0, -3.5),
                            ]
                            .iter()
                            .all(|&o| ground_z(world, eye_xy + o) >= deck_z - 6.0);
                            if !rim_stable {
                                continue;
                            }

                            // Verify the chasm opens up directly between eye_xy and the opposite wall.
                            let opp_xy = bridge_xy
                                - span_dir * (side * (half + 3.0))
                                - chasm_dir * (along * 10.0);
                            let opp_z = ground_z(world, opp_xy);
                            if opp_z < deck_z - 5.0 {
                                continue;
                            }

                            // Opposite cliff wall faces `span_dir * side`; reward sunlit cliff walls!
                            let wall_sun = (span_dir * side).dot(sun_xy);
                            let score =
                                drop * 1.4 + wall_sun * 22.0 - bridge_xy.distance(anchor) * 0.005;

                            let eye = DVec3::new(eye_xy.x, eye_xy.y, eye_ground + 10.0);
                            let target_xy =
                                bridge_xy - span_dir * (side * 10.0) - chasm_dir * (along * 12.0);
                            let target = DVec3::new(target_xy.x, target_xy.y, deck_z - 12.0);

                            if best.as_ref().is_none_or(|b| score > b.0) {
                                best = Some((score, eye, target));
                            }
                        }
                    }
                }
            }
        }
    }

    best.map(|(_, eye, target)| (eye, target))
}

fn preset_closeup_chasm_rim(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Low walking/rim view (~10 m above a Shattered Plains plateau lip) looking diagonally
    // across a sheer 50 m chasm wall & wooden bridge toward neighboring plateaus.
    let (warcamp, narak) = shattered_plains_anchor(world);
    let dir = (narak - warcamp).normalize_or_zero();
    let anchor = if warcamp.distance(narak) > 4_000.0 {
        warcamp + dir * 9_000.0
    } else {
        narak + DVec2::new(-2_000.0, 1_000.0)
    };

    // Bridges are few in the west, where plateaus are kilometres wide.
    let near =
        (0..10).find_map(|k| find_chasm_bridge_rim(world, anchor + dir * 3_000.0 * k as f64));
    let (eye, target) = near.unwrap_or_else(|| {
        // Fallback: find the steepest chasm rim drop near anchor.
        let mut best_drop = 0.0_f64;
        let mut best_rim = anchor;
        let mut best_chasm = anchor + DVec2::new(24.0, 0.0);
        for iy in -12..=12 {
            for ix in -12..=12 {
                let p = anchor + DVec2::new(ix as f64 * 16.0, iy as f64 * 16.0);
                let zp = ground_z(world, p);
                for &d in &[
                    DVec2::new(20.0, 0.0),
                    DVec2::new(-20.0, 0.0),
                    DVec2::new(0.0, 20.0),
                    DVec2::new(0.0, -20.0),
                ] {
                    let q = p + d;
                    let drop = zp - ground_z(world, q);
                    if drop > best_drop {
                        best_drop = drop;
                        best_rim = p - d * 0.5;
                        best_chasm = q + DVec2::new(-d.y, d.x) * 1.2;
                    }
                }
            }
        }
        let rz = ground_z(world, best_rim);
        (
            DVec3::new(best_rim.x, best_rim.y, rz + 10.0),
            DVec3::new(best_chasm.x, best_chasm.y, rz - 14.0),
        )
    });

    ShotSpec {
        name: "closeup_chasm_rim",
        filename: "12_closeup_chasm_rim.png",
        description: "~10 m Shattered Plains plateau rim looking across a sheer 50 m chasm & bridge",
        view: look_at_view(eye, target, 58.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

/// Find a sunlit lush Shinovar grass glade looking directly into dense `ShinOak` & `ShinPine` trees.
fn find_shinovar_forest_glade(world: &WorldPack, anchor: DVec2) -> Option<(DVec3, DVec3)> {
    let center_node = node_at(10, anchor);
    let max_x = (REGION_COLS << 10) - 1;
    let max_y = (REGION_ROWS << 10) - 1;

    struct TreePos {
        xy: DVec2,
        is_pine: bool,
    }

    let mut trees = Vec::new();
    let mut solid_xys = Vec::new();
    let mut zones = Vec::new();

    for dy in -1i64..=1 {
        for dx in -1i64..=1 {
            let nx = (center_node.x as i64 + dx).clamp(0, max_x as i64) as u32;
            let ny = (center_node.y as i64 + dy).clamp(0, max_y as i64) as u32;
            let node = NodeId::new(10, nx, ny);
            let zone = roshar_gen::generate_zone(world, node);
            let (solids, flora) = roshar_gen::objects_in_node(world, node);
            let origin = node.origin_m();

            for f in &flora {
                match f.species {
                    FloraSpecies::ShinOak => trees.push(TreePos {
                        xy: origin + DVec2::new(f.pos.x as f64, f.pos.y as f64),
                        is_pine: false,
                    }),
                    FloraSpecies::ShinPine => trees.push(TreePos {
                        xy: origin + DVec2::new(f.pos.x as f64, f.pos.y as f64),
                        is_pine: true,
                    }),
                    _ => {}
                }
            }
            for s in &solids {
                solid_xys.push(origin + DVec2::new(s.pos.x as f64, s.pos.y as f64));
            }
            zones.push((node, zone));
        }
    }

    if trees.is_empty() {
        return None;
    }

    // Check sunlit viewing headings (NW, N, W, NE — sun is SE so trunks & crowns are front/side-lit).
    let dirs = [
        DVec2::new(-0.72, 0.69).normalize(),
        DVec2::new(-0.20, 0.98).normalize(),
        DVec2::new(-0.96, 0.28).normalize(),
        DVec2::new(0.42, 0.91).normalize(),
    ];

    let mut best: Option<(f64, DVec3, DVec3)> = None;

    // Sample candidate glade camera spots across the central LOD 10 zone.
    let (c_node, c_zone) = &zones[4];
    let c_origin = c_node.origin_m();
    let cell_m = c_node.size_m() / NODE_QUADS as f64;

    for cy in (3..NODE_QUADS - 3).step_by(2) {
        for cx in (3..NODE_QUADS - 3).step_by(2) {
            let idx = (cy * NODE_QUADS + cx) as usize;
            if c_zone.cover.get(idx).copied() != Some(Ground::ShinGrass) {
                continue;
            }
            let eye_xy =
                c_origin + DVec2::new((cx as f64 + 0.5) * cell_m, (cy as f64 + 0.5) * cell_m);

            // Keep away from buildings/boulders and ensure a clean grassy foreground glade.
            if solid_xys
                .iter()
                .any(|&s| s.distance_squared(eye_xy) < 24.0 * 24.0)
            {
                continue;
            }
            if trees
                .iter()
                .any(|t| t.xy.distance_squared(eye_xy) < 13.5 * 13.5)
            {
                continue;
            }

            let ez_ground = ground_z(world, eye_xy);

            for &dir in &dirs {
                let mut near_oaks = 0u32;
                let mut near_pines = 0u32;
                let mut mid_trees = 0u32;
                let mut blocked = false;

                for t in &trees {
                    let delta = t.xy - eye_xy;
                    let dist = delta.length();
                    if dist > 95.0 {
                        continue;
                    }
                    let align = delta.dot(dir) / dist.max(1e-3);
                    if dist < 16.0 && align > 0.55 {
                        blocked = true;
                        break;
                    }
                    if align > 0.72 {
                        if (18.0..=55.0).contains(&dist) {
                            if t.is_pine {
                                near_pines += 1;
                            } else {
                                near_oaks += 1;
                            }
                        } else if (55.0..=95.0).contains(&dist) {
                            mid_trees += 1;
                        }
                    }
                }
                if blocked || (near_oaks + near_pines) < 3 {
                    continue;
                }

                // Prefer a lush glade with foreground grass leading into a mixed oak + pine grove!
                let fg_z = ground_z(world, eye_xy + dir * 24.0);
                let target_xy = eye_xy + dir * 48.0;
                let target_z = ground_z(world, target_xy);
                let slope_pen = ((target_z - ez_ground).abs() - 6.0).max(0.0) * 1.5
                    + ((fg_z - ez_ground).abs() - 4.0).max(0.0) * 1.2;

                let mix_bonus = if near_oaks >= 2 && near_pines >= 2 {
                    18.0
                } else if near_oaks >= 1 && near_pines >= 1 {
                    10.0
                } else {
                    0.0
                };
                let score = (near_oaks.min(7) as f64 + near_pines.min(7) as f64) * 3.0
                    + (mid_trees.min(12) as f64) * 1.1
                    + mix_bonus
                    - slope_pen;

                let eye = DVec3::new(eye_xy.x, eye_xy.y, ez_ground + 4.5);
                let target = DVec3::new(target_xy.x, target_xy.y, target_z + 7.5);

                if best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, eye, target));
                }
            }
        }
    }

    best.map(|(_, eye, target)| (eye, target))
}

fn preset_closeup_shinovar_forest(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Ground-level view (~4.5 m above lush Shinovar grass) looking across a sunlit glade
    // into dense ShinOak & ShinPine trees with visible bark, branches, and grass.
    let shin = find_settlement_kind(world, SettlementKind::Monastery)
        .or_else(|| find_settlement(world, "shin"))
        .map(|s| s.pos)
        .or_else(|| find_nation_center(world, "shinovar"))
        .or_else(|| find_biome_center(world, Biome::Shinovar))
        .unwrap_or(DVec2::new(WORLD_WIDTH_M * 0.14, WORLD_HEIGHT_M * 0.56));

    // Anchor ~1.1 km southwest of the Monastery (well outside its cleared 520 m radius).
    let anchor = shin + DVec2::new(-820.0, -760.0);

    let (eye, target) = find_shinovar_forest_glade(world, anchor).unwrap_or_else(|| {
        let gz = ground_z(world, anchor);
        let target_xy = anchor + DVec2::new(-38.0, 34.0);
        let tz = ground_z(world, target_xy);
        (
            DVec3::new(anchor.x, anchor.y, gz + 4.5),
            DVec3::new(target_xy.x, target_xy.y, tz + 7.5),
        )
    });

    ShotSpec {
        name: "closeup_shinovar_forest",
        filename: "13_closeup_shinovar_forest.png",
        description: "~4.5 m Shinovar sunlit grass glade looking into dense ShinOak & ShinPine forest",
        view: look_at_view(eye, target, 56.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

/// Check that the sightline between `eye` and `target` clears intermediate terrain by at least `margin_m`.
fn sightline_clear(world: &WorldPack, eye: DVec3, target: DVec3, margin_m: f64) -> bool {
    for step in 1..=7 {
        let t = step as f64 / 8.0;
        let p = eye.lerp(target, t);
        let gz = ground_z(world, p.truncate());
        if gz + margin_m > p.z {
            return false;
        }
    }
    true
}

fn preset_river_valley_lait(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Scenic view of a storm-sheltered Alethi river valley / lait showing the steep protective
    // eastern rock cliff, flowing river/creek with wet banks & riffles, stone storm-capture
    // cistern, terraced lavis farms, leeward flora, and sheltered storm-buttressed village.
    let (site_xy, site_z_f32) = roshar_gen::find_river_lait_vista(world);
    let site_z = (site_z_f32 as f64).max(ground_z(world, site_xy));

    // Inspect nearby LOD 10 tiles to locate the densest flowing PurelakeWater cells so the camera
    // frames river/creek water, terraced farms, village, and the towering eastern cliff together.
    let center_node = node_at(10, site_xy);
    let max_x = (REGION_COLS << 10) - 1;
    let max_y = (REGION_ROWS << 10) - 1;
    let mut water_sum = DVec2::ZERO;
    let mut water_cnt = 0u32;

    for dy in -1i64..=1 {
        for dx in -1i64..=1 {
            let nx = (center_node.x as i64 + dx).clamp(0, max_x as i64) as u32;
            let ny = (center_node.y as i64 + dy).clamp(0, max_y as i64) as u32;
            let node = NodeId::new(10, nx, ny);
            let zone = roshar_gen::generate_zone(world, node);
            let origin = node.origin_m();
            let cell_m = node.size_m() / NODE_QUADS as f64;
            for cy in 0..NODE_QUADS as usize {
                for cx in 0..NODE_QUADS as usize {
                    if zone.cover[cy * NODE_QUADS as usize + cx] == Ground::PurelakeWater {
                        let p = origin
                            + DVec2::new((cx as f64 + 0.5) * cell_m, (cy as f64 + 0.5) * cell_m);
                        if p.distance_squared(site_xy) <= 210.0 * 210.0 {
                            water_sum += p;
                            water_cnt += 1;
                        }
                    }
                }
            }
        }
    }

    let water_anchor = if water_cnt > 0 {
        water_sum / water_cnt as f64
    } else {
        site_xy + DVec2::new(-55.0, -35.0)
    };
    let side_sign = if water_anchor.y >= site_xy.y {
        1.0
    } else {
        -1.0
    };

    // Aim slightly east of the midpoint between the village and river so the steep eastern
    // protective rock cliff forms a dramatic amphitheater wall behind the sheltered village.
    let mid_xy = site_xy.lerp(water_anchor, 0.4);
    let target = DVec3::new(mid_xy.x, mid_xy.y, site_z + 12.0);

    // From the far bank or upstream, so that the river runs between the camera and the village.
    let across = (water_anchor - site_xy).normalize_or(DVec2::NEG_X);
    let bank = |turn: f64| water_anchor - site_xy + DVec2::from_angle(turn).rotate(across) * 150.0;
    let candidates = [
        bank(1.0),
        bank(-1.0),
        DVec2::new(-142.0, side_sign * 56.0),
        DVec2::new(-152.0, -side_sign * 58.0),
        DVec2::new(-165.0, side_sign * 82.0),
        DVec2::new(-175.0, side_sign * 42.0),
    ];

    let mut chosen_eye = None;
    for off in candidates {
        let eye_xy = site_xy + off;
        let ez = (ground_z(world, eye_xy) + 28.0).max(site_z + 38.0);
        let eye = DVec3::new(eye_xy.x, eye_xy.y, ez);
        if sightline_clear(world, eye, target, 4.0) {
            chosen_eye = Some(eye);
            break;
        }
    }

    let eye = chosen_eye.unwrap_or_else(|| {
        let eye_xy = site_xy + DVec2::new(-155.0, side_sign * 65.0);
        let ez = (ground_z(world, eye_xy) + 40.0).max(site_z + 48.0);
        DVec3::new(eye_xy.x, eye_xy.y, ez)
    });

    ShotSpec {
        name: "river_valley_lait",
        filename: "14_river_valley_lait.png",
        description: "Storm-sheltered Alethi river valley lait with eastern cliff, creek, farms, and village",
        view: look_at_view(eye, target, 56.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_horneater_peaks(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // High-altitude volcanic caldera in the Horneater Peaks showing steaming emerald-teal
    // geothermal mineral pools nestled among dark basalt ridges, rockbud rims, and snow peaks.
    let (pool_xy, pool_z_f32, crater_r) = roshar_gen::find_horneater_pool_vista(world);
    let pool_z = pool_z_f32 as f64;
    // Aim slightly above the pool center so the lower half shows the steaming emerald pool &
    // warm rockbud shore while the upper half frames dark basalt walls, snow peaks, and sky!
    let target = DVec3::new(pool_xy.x, pool_xy.y, pool_z + 32.0);
    // Sun comes from SE (+0.58, -0.46), so viewing from the SE/S lights the opposite caldera peaks.
    let sun_xy = DVec2::new(0.58, -0.46).normalize();

    let mut best: Option<(f64, DVec3)> = None;
    for i in 0..16 {
        let ang = i as f64 * (std::f64::consts::TAU / 16.0);
        let dir = DVec2::new(ang.cos(), ang.sin());
        for radius in [0.66, 0.80].map(|k| k * crater_r as f64) {
            let eye_xy = pool_xy + dir * radius;
            let eg = ground_z(world, eye_xy);
            let ez = (eg + 10.0).max(pool_z + 34.0);
            let eye = DVec3::new(eye_xy.x, eye_xy.y, ez);
            if !sightline_clear(
                world,
                eye,
                DVec3::new(pool_xy.x, pool_xy.y, pool_z + 4.0),
                3.0,
            ) {
                continue;
            }
            // Keep camera pitch scenic (-18°..-6°) so both the pool and snow-dusted rim/sky fit!
            let dz = target.z - eye.z;
            let pitch_deg = dz.atan2(radius).to_degrees();
            if !(-20.0..=-4.0).contains(&pitch_deg) {
                continue;
            }

            // Reward tall snow-dusted basalt caldera peaks framing the opposite side of the pool.
            let mut opp_peak = pool_z;
            for d in [0.85, 1.3, 1.9].map(|k| k * crater_r as f64) {
                opp_peak = opp_peak.max(ground_z(world, pool_xy - dir * d));
            }
            let opp_relief = (opp_peak - pool_z).clamp(0.0, 260.0);
            let sun_bonus = dir.dot(sun_xy) * 32.0;
            let pitch_bonus = 24.0 - (pitch_deg + 12.0).abs() * 2.5;
            let score = opp_relief * 1.15 + sun_bonus + pitch_bonus;

            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, eye));
            }
        }
    }

    let eye = best.map(|(_, e)| e).unwrap_or_else(|| {
        let eye_xy = pool_xy + DVec2::new(112.0, -92.0);
        let ez = (ground_z(world, eye_xy) + 14.0).max(pool_z + 42.0);
        DVec3::new(eye_xy.x, eye_xy.y, ez)
    });

    ShotSpec {
        name: "horneater_peaks",
        filename: "15_horneater_peaks.png",
        description: "Horneater Peaks volcanic caldera with steaming emerald geothermal pools and snow peaks",
        view: look_at_view(eye, target, 60.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_highstorm_warcamp(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Dramatic Highstorm Stormwall Impact at the Alethi Warcamp looking east (+X) into
    // the boiling black stormwall, branching & sheet lightning, wind-slanted rain curtains,
    // rain-drenched glistening stone streets & roofs, retracted flora, and Stormlight glow.
    let (warcamp, _) = shattered_plains_anchor(world);
    let tz = ground_z(world, warcamp);
    let eye_xy = warcamp + DVec2::new(-232.0, 36.0);
    let ez = ground_z(world, eye_xy).max(tz) + 22.0;
    let eye = DVec3::new(eye_xy.x, eye_xy.y, ez);
    // Look EAST (+X) directly across west-facing Stormlight windows of barracks & Dalinar's keep
    // straight into the towering boiling black Highstorm wall!
    let view = View {
        eye,
        yaw: 4.5_f32.to_radians(),
        pitch: -3.2_f32.to_radians(),
        fov: 62.0_f32.to_radians(),
        aspect,
        time,
    };

    ShotSpec {
        name: "highstorm_warcamp",
        filename: "16_highstorm_warcamp.png",
        description: "Highstorm Stormwall Impact over the Alethi Warcamp looking east into the boiling wall",
        view,
        weather: Weather::highstorm_impact(),
        figures: Vec::new(),
    }
}

fn preset_river_confluence(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Scenic elevated valley view over a verified Strahler tributary confluence where a
    // major tributary joins a wider parent trunk, showcasing flat-cross-section calm river
    // channels, continuous SDF shorelines, and wet-to-dry bank gradients.
    let (conf_xy, water_z_f32) =
        roshar_gen::find_river_confluence_vista(world).unwrap_or_else(|| {
            let (xy, z) = roshar_gen::find_river_lait_vista(world);
            (xy, z)
        });
    let water_z = (water_z_f32 as f64).max(ground_z(world, conf_xy));
    let target = DVec3::new(conf_xy.x, conf_xy.y, water_z + 4.0);

    // Search an 8-direction ring around the confluence for an unobstructed ~150 m elevated
    // vantage with sunlit banks looking cleanly across the merging Y-junction.
    let sun_xy = DVec2::new(0.58, -0.46).normalize();
    let mut best: Option<(f64, DVec3)> = None;
    for i in 0..8 {
        let ang = i as f64 * (std::f64::consts::TAU / 8.0) + 0.35;
        let dir = DVec2::new(ang.cos(), ang.sin());
        for &(dist, elev) in &[(340.0_f64, 145.0_f64), (420.0, 175.0)] {
            let eye_xy = conf_xy + dir * dist;
            let ez = (ground_z(world, eye_xy) + 32.0).max(water_z + elev);
            let eye = DVec3::new(eye_xy.x, eye_xy.y, ez);
            if !sightline_clear(world, eye, target, 6.0) {
                continue;
            }
            let pitch_deg = (target.z - eye.z).atan2(dist).to_degrees();
            if !(-32.0..=-14.0).contains(&pitch_deg) {
                continue;
            }
            let sun_bonus = dir.dot(sun_xy) * 18.0;
            let pitch_bonus = 24.0 - (pitch_deg + 22.0).abs() * 2.0;
            let score = sun_bonus + pitch_bonus;
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, eye));
            }
        }
    }

    let eye = best.map(|(_, e)| e).unwrap_or_else(|| {
        let eye_xy = conf_xy + DVec2::new(260.0, -240.0);
        let ez = (ground_z(world, eye_xy) + 45.0).max(water_z + 155.0);
        DVec3::new(eye_xy.x, eye_xy.y, ez)
    });

    ShotSpec {
        name: "river_confluence",
        filename: "17_river_confluence.png",
        description: "Verified Strahler river tributary confluence with smooth SDF shorelines and wet banks",
        view: look_at_view(eye, target, 56.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

/// Safe camera height helper ensuring `eye.z` stays well clear of terrain at `eye_xy`.
fn safe_eye(world: &WorldPack, eye_xy: DVec2, desired_z: f64, min_clearance_m: f64) -> DVec3 {
    let gz = ground_z(world, eye_xy);
    DVec3::new(eye_xy.x, eye_xy.y, desired_z.max(gz + min_clearance_m))
}

fn preset_kharbranth_port(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Over the harbour, up the terraces between the cliffs to the Conclave.
    let center = find_spot(world, "kharbranth")
        .map(|s| s.center)
        .or_else(|| find_settlement(world, "kharbranth").map(|s| s.pos))
        .unwrap_or(DVec2::new(3_083_650.0, 839_800.0));
    let eye = safe_eye(world, center + DVec2::new(-310.0, -275.0), 128.0, 45.0);
    let target = (center + DVec2::new(185.0, 250.0)).extend(120.0);
    ShotSpec {
        name: "kharbranth_port",
        filename: "18_kharbranth_port.png",
        description: "Kharbranth from over its harbour: painted houses on terraces between cliffs, the white Conclave at the top",
        view: look_at_view(eye, target, 56.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_thaylen_city_bay(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // West-bay overview looking east across Thaylen harbor/Field toward the N-S City Wall
    // (bronze breach), Low Ward, cymatic star Ancient Ward, stepped Loft Wards, and eastern Herald Temples.
    let center = find_spot(world, "thaylen")
        .map(|s| s.center)
        .or_else(|| find_settlement(world, "thaylen").map(|s| s.pos))
        .unwrap_or(DVec2::new(3_157_150.0, 472_000.0));
    let cz = ground_z(world, center);
    let eye_xy = center + DVec2::new(-920.0, -85.0);
    let eye = safe_eye(world, eye_xy, (cz + 235.0).max(265.0), 110.0);
    let target_xy = center + DVec2::new(220.0, 20.0);
    let tz = ground_z(world, target_xy);
    let target = DVec3::new(target_xy.x, target_xy.y, tz.max(cz) + 38.0);
    ShotSpec {
        name: "thaylen_city_bay",
        filename: "19_thaylen_city_bay.png",
        description: "West-bay view across Thaylen harbor toward the City Wall, Ancient Ward, stepped Loft Wards, and Herald Temples",
        view: look_at_view(eye, target, 56.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_yeddaw_trenches(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Over the fields and slots of Yeddaw to the Grand Indicium in its pit.
    let center = find_spot(world, "yeddaw")
        .map(|s| s.center)
        .or_else(|| find_settlement(world, "yeddaw").map(|s| s.pos))
        .unwrap_or(DVec2::new(1_765_376.0, 1_044_480.0));
    let cz = ground_z(world, center);
    let eye_xy = center + DVec2::new(-320.0, -340.0);
    let eye = safe_eye(world, eye_xy, cz + 135.0, 115.0);
    let target = DVec3::new(center.x + 25.0, center.y + 20.0, cz - 2.0);
    ShotSpec {
        name: "yeddaw_trenches",
        filename: "20_yeddaw_trenches.png",
        description: "Over the slots of Yeddaw, with fields between them, towards the Grand Indicium",
        view: look_at_view(eye, target, 58.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_tarnbacks(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // A group of them lives here, see `roshar_render::wild`.
    let on = DVec2::new(3_598_905.0, 900_966.0);
    let eye = on + DVec2::new(-3.0, -24.0);
    ShotSpec {
        name: "tarnbacks",
        filename: "40_tarnbacks.png",
        description: "Tarnbacks graze in the hills west of the Shattered Plains",
        view: look_at_view(
            eye.extend(ground_z(world, eye) + 5.5),
            on.extend(ground_z(world, on) + 4.4),
            50.0,
            aspect,
            time,
        ),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_chasm_floor(world: &WorldPack, aspect: f32, time: f32) -> Result<ShotSpec> {
    // At eye level on the floor of a chasm north-west of Narak, below trunks that a flood has jammed.
    let p = DVec2::new(4_430_700.0, 949_783.0);
    let eye = p.extend(ground_z(world, p) + 1.8);
    let ahead = DVec2::from_angle(-24f64.to_radians()) * 60.0;
    let target = eye + ahead.extend(60.0 * 17f64.to_radians().tan());
    Ok(ShotSpec {
        name: "chasm_floor",
        filename: "37_chasm_floor.png",
        description: "On the floor of a chasm in the Shattered Plains",
        view: look_at_view(eye, target, 62.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    })
}

fn preset_rall_elorim(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // From the bridge over the reservoir, up at the falls and the roof of rock.
    let center = find_settlement(world, "rall elorim")
        .map(|s| s.pos)
        .unwrap_or(DVec2::new(1_615_500.0, 2_635_500.0));
    let cz = ground_z(world, center + DVec2::new(-218.0, 74.0));
    let eye = (center + DVec2::new(-218.0, 74.0)).extend(cz + 18.0);
    let target = (center + DVec2::new(0.0, -23.0)).extend(cz + 78.0);
    ShotSpec {
        name: "rall_elorim",
        filename: "36_rall_elorim.png",
        description: "Rall Elorim under its roof of rock, with the falls and the temple in the reservoir",
        view: look_at_view(eye, target, 56.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_azimir_oathgate_dome(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Framing the ~200 m 12-buttressed Oathgate Dome of Azimir in the foreground plaza
    // and the bulbous curved Bronze Palace & star-radial Makabak urban grid behind.
    let center = find_spot(world, "azimir")
        .map(|s| s.center)
        .or_else(|| find_settlement(world, "azimir").map(|s| s.pos))
        .unwrap_or(DVec2::new(1_937_408.0, 1_126_400.0));
    let target_xy = center + DVec2::new(150.0, -130.0);
    let tz = ground_z(world, target_xy);
    let eye_xy = center + DVec2::new(740.0, -740.0);
    let eye = safe_eye(world, eye_xy, tz + 235.0, 145.0);
    let target = DVec3::new(target_xy.x, target_xy.y, tz + 26.0);
    ShotSpec {
        name: "azimir_oathgate_dome",
        filename: "21_azimir_oathgate_dome.png",
        description: "Framing the 200 m 12-buttressed Oathgate Dome of Azimir and curved Bronze Palace",
        view: look_at_view(eye, target, 54.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_akinah_rosette(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Closer, dramatic approach (~135 m altitude) over open ocean just outside the navigable
    // southern harbor gap in Akinah's 40-ft spearhead spike ring, looking NNW onto the bleached
    // island's 10-petaled roofless ruin rosette under eerie overcast storm-eye light.
    let center = find_spot(world, "akinah")
        .map(|s| s.center)
        .or_else(|| find_landmark(world, "akinah").map(|l| DVec2::new(l.pos.x, l.pos.y)))
        .or_else(|| find_settlement(world, "akinah").map(|s| s.pos))
        .unwrap_or(DVec2::new(419_060.0, 1_496_828.0));
    let cz = ground_z(world, center);
    let eye_xy = center + DVec2::new(240.0, -1_520.0);
    let eye = safe_eye(world, eye_xy, 135.0, 85.0);
    let target = DVec3::new(center.x - 10.0, center.y + 20.0, cz + 10.0);
    // Eerie calm overcast lighting echoing Akinah's perpetual circular storm-eye (*Dawnshard*).
    let overcast = Weather {
        sun: Vec3::new(0.45, -0.35, 0.52).normalize(),
        sun_light: Vec3::new(1.35, 1.38, 1.46),
        sky_light: Vec3::new(0.28, 0.34, 0.42),
        haze: Vec3::new(0.42, 0.47, 0.54),
        haze_per_metre: 0.000048,
        wind: glam::Vec2::new(-0.85, 0.25).normalize(),
        highstorm: 0.12,
        night: 0.0,
        overcast: 0.0,
        storm: roshar_render::Storm::High,
    };
    ShotSpec {
        name: "akinah_rosette",
        filename: "22_akinah_rosette.png",
        description: "Approaching northern Aimia's 40-ft spearhead spike ring, southern harbor gap, and 10-petaled roofless ruin rosette",
        view: look_at_view(eye, target, 56.0, aspect, time),
        weather: overcast,
        figures: Vec::new(),
    }
}

fn preset_reshi_taina(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Framing Relu-na's living carapace-ridged Tai-na greatshell island rising from warm
    // turquoise Reshi shallows, with jungle and ledge tents.
    let center = find_spot(world, "taina")
        .or_else(|| find_spot(world, "relu"))
        .map(|s| s.center)
        .or_else(|| find_landmark(world, "relu").map(|l| DVec2::new(l.pos.x, l.pos.y)))
        .unwrap_or(DVec2::new(2_666_496.0, 2_281_472.0));
    let cz = ground_z(world, center);
    let eye_xy = center + DVec2::new(-310.0, -295.0);
    let eye = safe_eye(world, eye_xy, 95.0, 45.0);
    let target = DVec3::new(
        center.x + 12.0,
        center.y + 12.0,
        (cz * 0.45).clamp(22.0, 56.0),
    );
    ShotSpec {
        name: "reshi_taina",
        filename: "23_reshi_taina.png",
        description: "Relu-na living carapace-ridged Tai-na greatshell island in turquoise Reshi shallows",
        view: look_at_view(eye, target, 56.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_iri_kasitor(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Looking SE from over the carved NW bay past the 4 golden Cusicesh pedestals rising
    // from open bay water toward the wooden pier and golden 4-story Iriali coastal skyline.
    let center = find_spot(world, "kasitor")
        .map(|s| s.center)
        .or_else(|| find_settlement(world, "kasitor").map(|s| s.pos))
        .unwrap_or(DVec2::new(1_272_050.0, 2_383_500.0));
    let eye_xy = center + DVec2::new(-760.0, 580.0);
    let eye = safe_eye(world, eye_xy, 108.0, 55.0);
    let target_xy = center + DVec2::new(-180.0, 140.0);
    let tz = ground_z(world, target_xy);
    let target = DVec3::new(target_xy.x, target_xy.y, tz + 18.0);
    ShotSpec {
        name: "iri_kasitor",
        filename: "24_iri_kasitor.png",
        description: "NW Kasitor Bay past the 4 golden Cusicesh pedestals toward wooden piers and golden 4-story Iriali skyline",
        view: look_at_view(eye, target, 54.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_rathalas_rift(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    let center =
        find_settlement(world, "rathalas").map_or(DVec2::new(4_126_100.0, 1_270_300.0), |s| s.pos);
    let lake = ground_z(world, center + DVec2::new(-1_100.0, -260.0));
    let eye = DVec3::new(center.x - 930.0, center.y - 150.0, lake + 128.0);
    let target = DVec3::new(center.x - 120.0, center.y + 14.0, lake + 38.0);
    ShotSpec {
        name: "rathalas_rift",
        filename: "25_rathalas_rift.png",
        description: "From above the Sea of Spears into the Rift, with the ruins of Rathalas on its ledges",
        view: look_at_view(eye, target, 58.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_nightwatcher_valley(aspect: f32, time: f32) -> ShotSpec {
    // Just above the trees, towards the fall in the southern cliffs.
    let (eye, target) = roshar_gen::valley_overlook();
    ShotSpec {
        name: "nightwatcher_valley",
        filename: "26_nightwatcher_valley.png",
        description: "The Valley of the Nightwatcher: a hollow full of forest with cliffs all around",
        view: look_at_view(eye, target, 58.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_valley_trail(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // On the trail, not far from the clearing where it ends.
    let (p, on) = roshar_gen::valley_trail(150.0);
    let eye = p.extend(ground_z(world, p) + 1.9);
    ShotSpec {
        name: "valley_trail",
        filename: "38_valley_trail.png",
        description: "The trail through the Valley of the Nightwatcher",
        view: look_at_view(
            eye,
            on.extend(ground_z(world, on) + 4.0),
            62.0,
            aspect,
            time,
        ),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_narak_plateaus(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Elevated oblique framing of Narak's 4 chasm-separated bridged plateaus
    // (Narak Prime crescent + Narak Two circular Oathgate + Narak Three & Four).
    let center = find_spot(world, "narak")
        .map(|s| s.center)
        .or_else(|| find_settlement(world, "narak").map(|s| s.pos))
        .or_else(|| find_settlement(world, "stormseat").map(|s| s.pos))
        .unwrap_or(DVec2::new(4_501_504.0, 937_984.0));
    let pz = plateau_z(world, center, 220.0);
    let target_xy = center + DVec2::new(-100.0, 10.0);
    let eye_xy = center + DVec2::new(-780.0, -760.0);
    let eye = safe_eye(world, eye_xy, pz + 435.0, 220.0);
    let target = DVec3::new(target_xy.x, target_xy.y, pz - 10.0);
    ShotSpec {
        name: "narak_plateaus",
        filename: "27_narak_plateaus.png",
        description: "Elevated oblique view of Narak's 4 chasm-separated bridged plateaus and circular Oathgate",
        view: look_at_view(eye, target, 54.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

fn preset_frostlands_crypts(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    // Framed from SSW over the open southern bay past dark granite coastal sea-stacks,
    // wooden piers, coastal lighthouse/watchtower, and snow-drifted Frostlands hills behind.
    let center = find_spot(world, "crypts")
        .or_else(|| find_spot(world, "shallow"))
        .map(|s| s.center)
        .or_else(|| find_settlement(world, "shallow crypts").map(|s| s.pos))
        .unwrap_or(DVec2::new(4_388_550.0, 443_600.0));
    let cz = ground_z(world, center);
    let eye_xy = center + DVec2::new(-240.0, -490.0);
    let eye = safe_eye(world, eye_xy, (cz + 68.0).max(82.0), 50.0);
    let target = DVec3::new(center.x + 35.0, center.y + 40.0, cz + 18.0);
    ShotSpec {
        name: "frostlands_crypts",
        filename: "28_frostlands_crypts.png",
        description: "SSW bay vista past dark granite sea-stacks, wooden piers, lighthouse, and snowy Frostlands hills",
        view: look_at_view(eye, target, 56.0, aspect, time),
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_have_unique_sequential_filenames_and_safe_views() {
        assert_eq!(PRESET_NAMES.len(), 40);
        let path = std::path::Path::new("../../world/build/roshar.world");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).expect("read roshar.world");
        let world = roshar_pack::codec::decode_world(&bytes).expect("decode roshar.world");
        let shots = all_presets(&world, 16.0 / 9.0, 0.0);
        assert_eq!(shots.len(), PRESET_NAMES.len());
        for (idx, shot) in shots.iter().enumerate() {
            let expected_prefix = format!("{:02}_", idx + 1);
            assert!(
                shot.filename.starts_with(&expected_prefix),
                "preset {} filename '{}' should start with '{expected_prefix}'",
                shot.name,
                shot.filename
            );
            assert!(
                shot.view.eye.is_finite(),
                "non-finite eye for {}",
                shot.name
            );
            let gz = ground_z(&world, shot.view.eye.truncate());
            assert!(
                shot.view.eye.z > gz,
                "preset {} camera clipped underground: eye.z={:.1} <= ground={:.1}",
                shot.name,
                shot.view.eye.z,
                gz
            );
        }
    }
}
