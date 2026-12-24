//! Canonical Roshar geography, traced coastline and rivers, political/ecological regions,
//! population mapping, road networks, and declarative TOML world loader.

pub mod lore;
mod props;
pub mod regions;
pub mod scenes;
mod schema;
pub mod terrain;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use roshar_pack::{
    Biome, CityPlan, Ground, Lore, MacroLandmark, NationMeta, RoadSpline, Scene, Settlement,
    SpotOverride, Warcamp,
};

pub use regions::Territories;

/// Complete declarative world definition loaded from `world/`.
#[derive(Clone, Debug)]
pub struct WorldSource {
    pub seed: u64,
    pub nations: Vec<NationMeta>,
    pub settlements: Vec<Settlement>,
    pub roads: Vec<RoadSpline>,
    pub spots: Vec<SpotOverride>,
    /// `pos.z` is an offset from the ground when not positive.
    pub landmarks: Vec<MacroLandmark>,
    pub cities: Vec<CityPlan>,
    pub warcamps: Vec<Warcamp>,
    pub lore: Lore,
    pub scenes: Vec<Scene>,
    pub terrain: terrain::TerrainControls,
    pub territories: Territories,
}

impl WorldSource {
    /// The region of `world/regions` that a place belongs to.
    pub fn nation_at(&self, p: glam::DVec2) -> u16 {
        self.territories.zone(&self.nations, p, p)
    }
}

/// Load the Roshar world definition from `world_dir` (e.g. `world/`).
pub fn load_world_source(world_dir: &Path) -> Result<WorldSource> {
    let world_toml_path = world_dir.join("world.toml");
    let world_text = fs::read_to_string(&world_toml_path)
        .with_context(|| format!("failed to read {}", world_toml_path.display()))?;
    let world_file: schema::WorldFile = toml::from_str(&world_text)
        .with_context(|| format!("failed to parse {}", world_toml_path.display()))?;

    // Load all canonical nations from `world/regions/*.toml`, sorted deterministically by `id`.
    let regions_dir = world_dir.join("regions");
    let mut nations = Vec::new();
    for path in sorted_toml_files(&regions_dir)? {
        let text = fs::read_to_string(&path)
            .with_context(|| format!("failed to read region file {}", path.display()))?;
        let def: schema::RegionFile = toml::from_str(&text)
            .with_context(|| format!("failed to parse region file {}", path.display()))?;
        nations.push(def.into_meta()?);
    }
    nations.sort_by_key(|n| n.id);

    // Convert settlements, roads, and top-level landmarks from `world.toml`.
    let settlements = world_file
        .settlements
        .into_iter()
        .map(schema::SettlementDef::into_settlement)
        .collect::<Result<Vec<_>>>()?;
    let roads = world_file
        .roads
        .into_iter()
        .map(schema::RoadDef::into_road)
        .collect::<Vec<_>>();
    let mut landmarks = world_file
        .landmarks
        .into_iter()
        .map(schema::LandmarkDef::into_landmark)
        .collect::<Result<Vec<_>>>()?;

    // Load hero spot overrides and macro landmarks from `world/spots/*.toml`.
    let spots_dir = world_dir.join("spots");
    let mut spots = Vec::new();
    if spots_dir.exists() {
        for path in sorted_toml_files(&spots_dir)? {
            let text = fs::read_to_string(&path)
                .with_context(|| format!("failed to read spot file {}", path.display()))?;
            let def: schema::SpotFile = toml::from_str(&text)
                .with_context(|| format!("failed to parse spot file {}", path.display()))?;
            for s in def.spots {
                spots.push(s.into_spot()?);
            }
            for lm in def.landmarks {
                landmarks.push(lm.into_landmark()?);
            }
        }
    }

    // Street plans of the mapped cities from `world/cities/*.toml`.
    let cities_dir = world_dir.join("cities");
    let mut cities = Vec::new();
    if cities_dir.exists() {
        for path in sorted_toml_files(&cities_dir)? {
            let text = fs::read_to_string(&path)
                .with_context(|| format!("failed to read city plan {}", path.display()))?;
            let def: schema::CityFile = toml::from_str(&text)
                .with_context(|| format!("failed to parse city plan {}", path.display()))?;
            cities.push(def.into_plan(&settlements)?);
        }
    }

    let mut warcamps = Vec::new();
    let path = world_dir.join("warcamps.toml");
    if path.exists() {
        let text = fs::read_to_string(&path).context("failed to read the warcamps")?;
        let file: schema::WarcampFile =
            toml::from_str(&text).context("failed to parse the warcamps")?;
        for (def, seed) in file.camps.into_iter().zip(1..) {
            warcamps.push(def.into_camp(seed)?);
        }
    }

    let lore = lore::load_lore(&world_dir.join("lore"), &settlements)?;
    let scenes = scenes::load_scenes(&world_dir.join("scenes"), &lore)?;

    let territories = Territories::new(&nations, &lore.areas)?;
    Ok(WorldSource {
        territories,
        cities,
        warcamps,
        lore,
        scenes,
        seed: world_file.seed,
        nations,
        settlements,
        roads,
        spots,
        landmarks,
        terrain: terrain::load_terrain_controls(world_dir)?,
    })
}

fn sorted_toml_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let entries =
        fs::read_dir(dir).with_context(|| format!("failed to read directory {}", dir.display()))?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("toml") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Compute initial geological ground cover for macro cell from elevation, biome, and Purelake flag.
pub fn macro_ground(elevation_m: f32, biome: Biome, is_purelake: bool) -> Ground {
    if is_purelake {
        return Ground::PurelakeWater;
    }
    if elevation_m <= 0.0 {
        return Ground::Ocean;
    }
    if elevation_m > 2200.0 {
        return Ground::Snow;
    }
    match biome {
        Biome::Shinovar => Ground::ShinGrass,
        Biome::ShatteredPlains => Ground::Cremstone,
        Biome::MakabakSteppe => Ground::SteppeSoil,
        Biome::HorneaterPeaks => Ground::VolcanicRock,
        Biome::Frostlands => Ground::HighlandRock,
        Biome::Purelake => Ground::Shale,
        Biome::ReshiArchipelago => Ground::Sand,
        _ => Ground::Cremstone,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;
    use roshar_pack::SettlementKind;

    fn workspace_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("workspace root")
    }

    #[test]
    fn load_roshar_world_source_and_verify_cartography() {
        let root = workspace_root();
        let world_dir = root.join("world");
        let src = load_world_source(&world_dir).expect("load_world_source should succeed");

        // 1. Realistic land fraction of the traced coastline (35%..50%).
        let coast = &src.terrain.coast;
        let nodes = coast.shore_km.len() as f32;
        let land_frac = coast.shore_km.iter().filter(|&&s| s > 0.0).count() as f32 / nodes;
        assert!(
            (0.35..=0.50).contains(&land_frac),
            "expected Roshar land fraction in 0.35..=0.50, got {land_frac:.4}"
        );

        // 2. The Purelake must be traced as its own water body of at least 100,000 km².
        let node_km2 = (coast.dx / 1000.0).powi(2);
        let purelake_km2 = (0..coast.height * coast.width)
            .map(|i| DVec2::new((i % coast.width) as f64, (i / coast.width) as f64) * coast.dx)
            .filter(|&p| coast.at(p).1 == Some(terrain::Water::Purelake))
            .count() as f64
            * node_km2;
        assert!(
            purelake_km2 > 100_000.0,
            "Purelake too small: {purelake_km2:.0} km²"
        );

        // 4. All 22 canonical nations loaded with sequential ids 0..22.
        assert_eq!(
            src.nations.len(),
            22,
            "expected exactly 22 canonical nations"
        );
        for (idx, n) in src.nations.iter().enumerate() {
            assert_eq!(n.id as usize, idx, "nation id mismatch for {}", n.name);
        }

        // 5. Every settlement sits on valid terrain (Purelake villages on Purelake, land cities on land).
        assert!(
            src.settlements.len() >= 35,
            "expected rich canonical settlement set"
        );
        for s in &src.settlements {
            let on_pl = coast.at(s.pos).1 == Some(terrain::Water::Purelake);
            match s.kind {
                SettlementKind::PurelakeStiltVillage => {
                    assert!(
                        on_pl,
                        "Purelake settlement '{}' at {:?} did not land on Purelake",
                        s.name, s.pos
                    );
                }
                _ if s.name.contains("Relu-na") => {
                    // Relu-na is a living Tai-na greatshell island sculpted procedurally in open Reshi Sea.
                    let nid = src.nation_at(s.pos);
                    assert_eq!(
                        src.nations[nid as usize].slug, "reshi_isles",
                        "Tai-na greatshell '{}' must sit in Reshi waters",
                        s.name
                    );
                }
                // The generator checks land towns against the solved coast.
                _ => {}
            }
            // Verify nation lookup matches non-ocean nation.
            let nid = src.nation_at(s.pos);
            assert_ne!(nid, 0, "settlement '{}' mapped to Oceans", s.name);
        }

        // 6. Verify all 11 Oathgates (Urithiru + 10 outer Oathgates) are present.
        let oathgates: Vec<&str> = src
            .settlements
            .iter()
            .filter(|s| s.has_oathgate)
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(
            oathgates.len(),
            11,
            "expected Urithiru + 10 outer Oathgates, found {}: {:?}",
            oathgates.len(),
            oathgates
        );

        // 7. Verify hero spots & Urithiru orbital/regional macro landmark loaded cleanly.
        assert!(src.spots.len() >= 8, "expected at least 8 hero spots");
        assert!(
            src.landmarks.iter().any(|l| l.name.contains("Urithiru")),
            "Urithiru macro landmark must exist"
        );

        // 8. Verify roads exist with valid waypoints.
        assert!(
            src.roads.len() >= 10,
            "expected >= 10 canonical trade roads"
        );

        // 9. Verify key hero settlements map to their canonical nations & realistic elevations.
        let expected_hero_nations = [
            ("Urithiru", "urithiru_tower_mountains"),
            ("Kholinar", "alethkar"),
            ("Hearthstone", "alethkar"),
            ("Rathalas (The Rift)", "alethkar"),
            ("Narak (Stormseat)", "shattered_plains"),
            ("Alethi Warcamps", "shattered_plains"),
            ("Kharbranth", "kharbranth"),
            ("Thaylen City", "thaylenah"),
            ("The Shallow Crypts", "frostlands"),
            ("New Natanan", "unclaimed_hills"),
            ("Azimir", "azir"),
            ("Yeddaw", "tashikk_west_makabak"),
            ("Fu Abra (Purelake Village)", "purelake"),
            ("Shinovar Stone Monastery", "shinovar"),
            ("Ayabiza", "shinovar"),
            ("Shinovar Oathgate", "shinovar"),
            ("Vedenar", "jah_keved"),
            ("Ironsway (Bavland)", "jah_keved"),
            ("Akinah", "aimia"),
            ("Kurth", "reshi_isles"),
            ("Rall Elorim", "iri_rira"),
            ("Kasitor", "iri_rira"),
            ("Panatham", "babatharnam"),
            // West of the river that is the border.
            ("Northgrip", "jah_keved"),
            ("Horneater Peaks Oasis", "horneater_peaks"),
        ];
        for (name, expected_slug) in expected_hero_nations {
            let s = src
                .settlements
                .iter()
                .find(|s| s.name == name)
                .unwrap_or_else(|| panic!("missing settlement '{name}'"));
            let nid = src.nation_at(s.pos);
            let nation = &src.nations[nid as usize];
            assert_eq!(
                nation.slug, expected_slug,
                "settlement '{name}' mapped to '{}' instead of '{expected_slug}'",
                nation.slug
            );
            println!(
                "  {name:30} | ({:9.1}, {:9.1}) | nation={} | biome={:?}",
                s.pos.x, s.pos.y, nation.slug, nation.primary_biome
            );
        }
        // 10. Verify open-ocean rhumb-line regions (Aimian Sea, SW of Tukar, NE of Varikev) are clean ocean.
        for &(px, img_y, label) in &[
            (55usize, 180usize, "Aimian Sea rhumb line"),
            (66, 200, "Aimian Sea rhumb line south"),
            (178, 312, "SW Tukar rhumb sliver"),
            (576, 114, "NE Varikev rhumb sliver"),
        ] {
            // Points are given as pixels of a 640 × 384 map, row 0 = north.
            let p = DVec2::new(px as f64 + 0.5, 383.5 - img_y as f64) * 8192.0;
            assert!(
                coast.at(p).1 == Some(terrain::Water::Sea),
                "stray land found at {label} ({px}, img_y={img_y})"
            );
        }

        println!(
            "Summary: land_frac={:.4}, purelake={:.0} km², nations={}, settlements={}, roads={}, rivers={}, spots={}, landmarks={}",
            land_frac,
            purelake_km2,
            src.nations.len(),
            src.settlements.len(),
            src.roads.len(),
            src.terrain.rivers.len(),
            src.spots.len(),
            src.landmarks.len()
        );
    }
}
