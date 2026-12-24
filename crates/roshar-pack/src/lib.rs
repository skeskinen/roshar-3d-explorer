//! Compiled binary world and zone packs for Simulated Roshar.
//!
//! Everything is in a right-handed world
//! frame (`x` east, `y` north, `z` up, metres). Packs store compact geometric,
//! geological, biological, and habitation descriptions; meshes and textures
//! are grown procedurally at load time by `roshar-render`.
//!
//! Roshar (`5,242.88 km × 3,145.73 km`) is organized into a `20 × 12` grid of
//! `262,144 m` (`2^18 m`) **Regions** (`LOD 0`). Every region carries a tiny
//! fixed LOD 0 budget inside [`WorldPack`] so the entire planet renders at all
//! times from any altitude. Zooming anywhere subdivides a `2×2` quadtree from
//! `LOD 0` (`262,144 m`) down to `LOD 12` (`64 m`, the finest chunk scale),
//! loading prebuilt hero [`ZonePack`]s or generating detail layers on demand.

pub mod codec;
mod era;
mod lore;
mod scene;

use glam::{DVec2, DVec3, Quat, Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};

pub use era::*;
pub use lore::*;
pub use scene::*;

/// Regions east-to-west across Roshar.
pub const REGION_COLS: u32 = 20;
/// Regions south-to-north across Roshar.
pub const REGION_ROWS: u32 = 12;
/// Total LOD 0 regions that always render together.
pub const REGION_COUNT: usize = (REGION_COLS * REGION_ROWS) as usize;

/// Edge length of one LOD 0 region, metres (`2^18 m` = 262.144 km).
pub const REGION_SIZE_M: f64 = 262_144.0;
/// Total world width, metres (5,242.88 km).
pub const WORLD_WIDTH_M: f64 = REGION_SIZE_M * REGION_COLS as f64;
/// Total world height, metres (3,145.728 km).
pub const WORLD_HEIGHT_M: f64 = REGION_SIZE_M * REGION_ROWS as f64;

/// Maximum quadtree subdivision depth (`262,144 / 2^14 = 16 m` chunk, `0.5 m` vertex spacing underfoot).
pub const MAX_LOD: u8 = 14;

/// Quads along one edge of a LOD 0 region terrain tile (`16×16` = 512 tris/region,
/// 122,880 tris for the entire planet).
pub const LOD0_QUADS: u32 = 16;
/// Vertices along one edge of a LOD 0 region terrain tile.
pub const LOD0_VERTS: usize = (LOD0_QUADS + 1) as usize;
/// Cover/biome texels along one edge of a LOD 0 region.
pub const LOD0_COVER_SIDE: u32 = 32;

/// Quads along one edge of a detail quadtree node (`LOD 1..=12`).
pub const NODE_QUADS: u32 = 32;
/// Vertices along one edge of a detail quadtree node.
pub const NODE_VERTS: usize = (NODE_QUADS + 1) as usize;

/// Sea level in metres.
pub const SEA_LEVEL_M: f32 = 0.0;

/// Unique identifier for a quadtree tile anywhere on Roshar.
///
/// At `lod == 0`, `x in 0..REGION_COLS` and `y in 0..REGION_ROWS`.
/// At `lod > 0`, `x in 0..(REGION_COLS << lod)` and `y in 0..(REGION_ROWS << lod)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeId {
    pub lod: u8,
    pub x: u32,
    pub y: u32,
}

impl NodeId {
    pub const fn new(lod: u8, x: u32, y: u32) -> Self {
        Self { lod, x, y }
    }

    /// Edge size of this node in metres.
    pub fn size_m(self) -> f64 {
        REGION_SIZE_M / (1u64 << self.lod) as f64
    }

    /// South-west corner in world metres.
    pub fn origin_m(self) -> DVec2 {
        let s = self.size_m();
        DVec2::new(self.x as f64 * s, self.y as f64 * s)
    }

    /// Centre in world metres.
    pub fn center_m(self) -> DVec2 {
        let s = self.size_m();
        DVec2::new((self.x as f64 + 0.5) * s, (self.y as f64 + 0.5) * s)
    }

    /// The four child nodes at `self.lod + 1`.
    pub fn children(self) -> [NodeId; 4] {
        let lod = self.lod + 1;
        let bx = self.x * 2;
        let by = self.y * 2;
        [
            NodeId::new(lod, bx, by),
            NodeId::new(lod, bx + 1, by),
            NodeId::new(lod, bx, by + 1),
            NodeId::new(lod, bx + 1, by + 1),
        ]
    }

    /// Parent node at `self.lod - 1`, if `lod > 0`.
    pub fn parent(self) -> Option<NodeId> {
        if self.lod == 0 {
            None
        } else {
            Some(NodeId::new(self.lod - 1, self.x / 2, self.y / 2))
        }
    }

    /// Index into the `REGION_COLS × REGION_ROWS` LOD 0 region array.
    pub fn region_index(self) -> usize {
        let rx = (self.x >> self.lod).min(REGION_COLS - 1);
        let ry = (self.y >> self.lod).min(REGION_ROWS - 1);
        (ry * REGION_COLS + rx) as usize
    }

    /// Normalized world UV `[0..1, 0..1]` of the node centre.
    pub fn center_uv(self) -> Vec2 {
        let c = self.center_m();
        Vec2::new((c.x / WORLD_WIDTH_M) as f32, (c.y / WORLD_HEIGHT_M) as f32)
    }
}

/// Surface ground material covering a terrain cell.
/// Ground cover kinds, tailored to Roshar's geology and habitation.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Ground {
    /// Deep ocean seabed / open ocean surface.
    Ocean = 0,
    /// Shallow turquoise Purelake or coastal shoal water.
    PurelakeWater = 1,
    /// Exposed stratified cremstone bedrock (eastern & central Roshar).
    Cremstone = 2,
    /// Weathered grey-brown shale and scree (hills, laits, borderlands).
    Shale = 3,
    /// Shattered Plains dark wet chasm stone & silt floor.
    ChasmRock = 4,
    /// Sparse crem-crusted highland soil with rockbud/moss pockets.
    HighlandRock = 5,
    /// Dry ochre-tan steppe earth (Azir, Emul, Tukar, Marat).
    SteppeSoil = 6,
    /// Rich dark earth & lush non-retracting green grass (Shinovar).
    ShinGrass = 7,
    /// Cultivated lavis polyp / soulcast grain fields & terraced farms.
    Farmland = 8,
    /// High-altitude snow, frost, and glacial ice (Misted Mtns, Urithiru, Frostlands).
    Snow = 9,
    /// Volcanic dark basalt / obsidian slopes (Horneater Peaks).
    VolcanicRock = 10,
    /// Coastal sand, shell beaches, and Reshi tropical coves.
    Sand = 11,
    /// Laid stone cobble & Vorin storm-paved avenues / plazas.
    Cobble = 12,
    /// Packed crem-and-gravel trade roads & village footpaths.
    Road = 13,
    /// Cleared trodden earth inside warcamps, yards, and shepherd enclosures.
    TroddenEarth = 14,
    /// Building foundation pad (stone plinth).
    Foundation = 15,
}

impl Ground {
    pub const COUNT: usize = 16;
    pub const ALL: [Ground; Self::COUNT] = [
        Ground::Ocean,
        Ground::PurelakeWater,
        Ground::Cremstone,
        Ground::Shale,
        Ground::ChasmRock,
        Ground::HighlandRock,
        Ground::SteppeSoil,
        Ground::ShinGrass,
        Ground::Farmland,
        Ground::Snow,
        Ground::VolcanicRock,
        Ground::Sand,
        Ground::Cobble,
        Ground::Road,
        Ground::TroddenEarth,
        Ground::Foundation,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }

    pub fn is_water(self) -> bool {
        matches!(self, Ground::Ocean | Ground::PurelakeWater)
    }

    pub fn is_human_surface(self) -> bool {
        matches!(
            self,
            Ground::Cobble
                | Ground::Road
                | Ground::TroddenEarth
                | Ground::Foundation
                | Ground::Farmland
        )
    }
}

/// Canonical ecological / political biome identity for a region or cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Biome {
    Ocean = 0,
    /// Alethkar: wind-scoured cremstone plains, deep laits, dense rockbuds & farms.
    AlethiHeartland = 1,
    /// Shattered Plains: geometric canyon-split cremstone plateaus & deep wet chasms.
    ShatteredPlains = 2,
    /// Eastern storm-blasted barrens (New Natanan, Dawn's Shadow, Unclaimed Hills).
    StormBarrens = 3,
    /// Frostlands & southern cold highlands.
    Frostlands = 4,
    /// Jah Keved & Bavland: rocky highland valleys and storm-carved ridges.
    VedenHighlands = 5,
    /// Horneater Peaks: volcanic peaks, caldera snow, warm mineral pools.
    HorneaterPeaks = 6,
    /// Tower Mountains & Urithiru: sheer glacial alpine peaks.
    TowerMountains = 7,
    /// The Purelake: shallow warm turquoise inland sea with stone islets.
    Purelake = 8,
    /// Makabaki steppes & farmlands (Azir, Emul, Tukar, Tashikk).
    MakabakSteppe = 9,
    /// Shinovar: sheltered behind the Misted Mountains — green grass, real trees, earth.
    Shinovar = 10,
    /// Misted Mountains: colossal western barrier range catching highstorms.
    MistedMountains = 11,
    /// Coastal trade kingdoms (Thaylenah, Kharbranth, Iri, Rira, Herdaz).
    StormCoast = 12,
    /// Reshi Isles: warm northern archipelago & greatshell reefs.
    ReshiArchipelago = 13,
    /// Aimia: shattered storm-haunted western islands.
    AimianRuins = 14,
    /// The Valley / central-south forested refuge.
    NightwatcherValley = 15,
}

impl Biome {
    pub const COUNT: usize = 16;
    pub const ALL: [Biome; Self::COUNT] = [
        Biome::Ocean,
        Biome::AlethiHeartland,
        Biome::ShatteredPlains,
        Biome::StormBarrens,
        Biome::Frostlands,
        Biome::VedenHighlands,
        Biome::HorneaterPeaks,
        Biome::TowerMountains,
        Biome::Purelake,
        Biome::MakabakSteppe,
        Biome::Shinovar,
        Biome::MistedMountains,
        Biome::StormCoast,
        Biome::ReshiArchipelago,
        Biome::AimianRuins,
        Biome::NightwatcherValley,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }
}

/// Procedural flora species native to Roshar (plus Shinovar's Earth-like trees).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum FloraSpecies {
    /// Hard-shelled rockbud with retractable green tendrils.
    Rockbud = 0,
    /// Thick stony-barked shrub growing in sheltered laits and chasm lips.
    Shalebark = 1,
    /// Tall jointed reed/stalk storing sap, swaying in eastern wind.
    Knobweed = 2,
    /// Broad low fan-frond creeper clinging to leeward slopes.
    Pralla = 3,
    /// Cultivated fleshy grain-polyp stalks in sheltered farming valleys.
    LavisPolyp = 4,
    /// Thick wind-twisted eastern tree with heavy stony bark & sparse leeward crown.
    StormTree = 5,
    /// Shinovar deciduous broadleaf oak/elm (only west of Misted Mountains).
    ShinOak = 6,
    /// Shinovar / alpine evergreen pine.
    ShinPine = 7,
}

impl FloraSpecies {
    pub const COUNT: usize = 8;
    pub const ALL: [FloraSpecies; Self::COUNT] = [
        FloraSpecies::Rockbud,
        FloraSpecies::Shalebark,
        FloraSpecies::Knobweed,
        FloraSpecies::Pralla,
        FloraSpecies::LavisPolyp,
        FloraSpecies::StormTree,
        FloraSpecies::ShinOak,
        FloraSpecies::ShinPine,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }
}

/// Architectural & prop materials painted procedurally into the GPU surface array.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Material {
    /// Layered pale crem-plastered masonry (typical Vorin storm walls).
    CremStone = 0,
    /// Dressed dark grey granite / basalt ashlar (keeps, Urithiru, forts).
    DarkAshlar = 1,
    /// Pale ivory / limestone terrace stone (Kharbranth, Azimir, Thaylen).
    PaleLimestone = 2,
    /// Weathered storm-darkened timber (shuttered doors, stilts, warcamp bridges).
    Timber = 3,
    /// Slate or crem-baked stone roof tiles (east-sloped storm roofs).
    StormRoof = 4,
    /// Woven canvas / pavilion tents & warcamp banners (tinted per highprince).
    Canvas = 5,
    /// Cast bronze / soulcast metal (Oathgate discs, windblades, domes).
    Bronze = 6,
    /// Natural rock / field boulders & dry-stone shepherd walls.
    FieldStone = 7,
    /// Warm terracotta / ochre stucco (Makabak / Azir / Emul).
    OchrePlaster = 8,
    /// Glowing infused glass / Stormlight window accents.
    StormlightGlass = 9,
    /// Front of a town house: a row of doors, then rows of shuttered windows. The renderer fits
    /// whole bays and storeys to the walls of a box.
    Facade = 10,
    /// Banded red, white and orange rock of the windblades, in level layers.
    Strata = 11,
    /// Tall window of Urithiru: panes between bronze bars, floor by floor. Laid out in metres.
    Glass = 12,
    /// Rows of crops, in the colour of the tint.
    Crop = 13,
    /// Wall inside Urithiru: doors below and windows above under round arches, warm in the light of
    /// lamps. Laid out in metres.
    Cloister = 14,
    /// As `Facade`, for the dry west: plaster, pointed windows with lattices, and bands of tiles.
    Lattice = 15,
    /// Glass and obsidian of Shadesmar: dark inside, bright along its edges. The tint gives the colour.
    Prism = 16,
}

impl Material {
    pub const COUNT: usize = 17;
    pub const ALL: [Material; Self::COUNT] = [
        Material::CremStone,
        Material::DarkAshlar,
        Material::PaleLimestone,
        Material::Timber,
        Material::StormRoof,
        Material::Canvas,
        Material::Bronze,
        Material::FieldStone,
        Material::OchrePlaster,
        Material::StormlightGlass,
        Material::Facade,
        Material::Strata,
        Material::Glass,
        Material::Crop,
        Material::Cloister,
        Material::Lattice,
        Material::Prism,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }
}

/// Geometric primitive shapes grown into procedural meshes at load time.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Shape {
    /// Axis-aligned box with half extents `half`.
    Box = 0,
    /// Upright cylinder along +Z (`half.x` bottom radius, `half.y` top radius, `half.z` half height).
    Cylinder = 1,
    /// Procedural lumpy boulder / field rock (`half` = semi-axes).
    Rock = 2,
    /// Roshar east-sloped storm-buttressed wedge/building (ramps down toward +X east!).
    StormWedge = 3,
    /// Domed stone pavilion / Makabaki roof dome.
    Dome = 4,
    /// Pitched roof hut (Shinovar / sheltered valley cottages & shepherd huts).
    GableHouse = 5,
    /// Circular Oathgate / plaza plinth with carved rim.
    OathgateRing = 6,
    /// Stepped spire / Urithiru tier segment.
    SteppedTier = 7,
    /// Stretch of a stone fin along x: broad at the foot, thin and leaning towards +y at the crest.
    Fin = 8,
    /// Pitched roof with its ridge along x.
    GableRoof = 9,
    /// Hipped roof with its ridge along x.
    HipRoof = 10,
    /// Crenellated parapets along both sides (±y) of a wall walk running along x.
    Battlement = 11,
    /// Hull of a ship with its deck, the bow towards +X.
    Hull = 12,
    /// Sail across the ship, filled by a wind from behind.
    Sail = 13,
    /// Top of an archway across x: a block with a round arch cut out of its underside. The arch is a
    /// half circle where `half.z` is half of `half.x`.
    Arch = 14,
    /// Quarter of an upright cylinder. Its corner is at (+x, -y), its curve towards (-x, +y).
    Quarter = 15,
    /// Box without its back (+y), so that it can be seen through from there.
    Pane = 16,
    /// Railing along x on twelve posts.
    Balustrade = 17,
    /// Smooth dome that swells over its foot and runs out into a tip, with twelve ribs.
    Bulb = 18,
    /// Smooth half of an ellipsoid with twenty-four ribs.
    Cupola = 19,
    /// The roof of rock over Rall Elorim: a half disc towards +x, its root the curve.
    Overhang = 20,
    /// Windblades: a whole fin along x that bows out towards +y, from nearly straight to strongly bent.
    Blade0 = 21,
    Blade1 = 22,
    Blade2 = 23,
    Blade3 = 24,
    /// Vines that hang from +z against a wall at +y.
    Vines = 25,
    /// A clump of curved leaves that stand up from the ground, open to all sides.
    Fronds = 26,
    /// A branching stem, like coral or a small tree.
    Coral = 27,
    /// A roof that comes down towards +x, where the storms come from, with a rounded crest over -x.
    LeeRoof = 28,
}

impl Shape {
    pub const COUNT: usize = 29;
    pub const ALL: [Shape; Self::COUNT] = [
        Shape::Box,
        Shape::Cylinder,
        Shape::Rock,
        Shape::StormWedge,
        Shape::Dome,
        Shape::GableHouse,
        Shape::OathgateRing,
        Shape::SteppedTier,
        Shape::Fin,
        Shape::GableRoof,
        Shape::HipRoof,
        Shape::Battlement,
        Shape::Hull,
        Shape::Sail,
        Shape::Arch,
        Shape::Quarter,
        Shape::Pane,
        Shape::Balustrade,
        Shape::Bulb,
        Shape::Cupola,
        Shape::Overhang,
        Shape::Blade0,
        Shape::Blade1,
        Shape::Blade2,
        Shape::Blade3,
        Shape::Vines,
        Shape::Fronds,
        Shape::Coral,
        Shape::LeeRoof,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }
}

/// One built or geological solid piece.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Solid {
    /// Centre position relative to the owning zone's origin (or world metres for macro landmarks).
    pub pos: Vec3,
    /// Orientation quaternion.
    pub rot: Quat,
    /// Half-extents or shape-specific parameters, metres.
    pub half: Vec3,
    pub shape: Shape,
    pub material: Material,
    /// Linear RGB tint (1,1,1 = untinted).
    pub tint: [f32; 3],
    /// Minimum LOD level at which this solid should start rendering (0 = visible from orbit).
    pub min_lod: u8,
}

/// One procedural flora instance inside a zone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloraInstance {
    /// Local `(x, y)` metres from zone origin; `z` sits on terrain surface.
    pub pos: Vec2,
    pub z: f32,
    pub height: f32,
    pub radius: f32,
    pub species: FloraSpecies,
    pub yaw: f32,
    pub seed: u16,
}

/// Settlement hierarchy from lone shepherd's huts to imperial capitals.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum SettlementKind {
    ShepherdHut = 0,
    Hamlet = 1,
    Village = 2,
    Town = 3,
    City = 4,
    Capital = 5,
    Warcamp = 6,
    PurelakeStiltVillage = 7,
    Monastery = 8,
    Urithiru = 9,
}

impl SettlementKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::ShepherdHut),
            1 => Some(Self::Hamlet),
            2 => Some(Self::Village),
            3 => Some(Self::Town),
            4 => Some(Self::City),
            5 => Some(Self::Capital),
            6 => Some(Self::Warcamp),
            7 => Some(Self::PurelakeStiltVillage),
            8 => Some(Self::Monastery),
            9 => Some(Self::Urithiru),
            _ => None,
        }
    }

    /// Typical settlement radius in metres for clearing flora and placing buildings.
    pub fn radius_m(self) -> f32 {
        match self {
            Self::ShepherdHut => 35.0,
            Self::Hamlet => 120.0,
            Self::Village => 280.0,
            Self::Town => 850.0,
            Self::City => 2_800.0,
            Self::Capital => 5_500.0,
            Self::Warcamp => 1_400.0,
            Self::PurelakeStiltVillage => 220.0,
            Self::Monastery => 450.0,
            Self::Urithiru => 3_600.0,
        }
    }
}

/// A canonical or macro-planned settlement stored in `WorldPack`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settlement {
    pub name: String,
    pub region_id: u16,
    /// World coordinates in metres.
    pub pos: DVec2,
    pub kind: SettlementKind,
    /// Estimated population (drives procedural building density & farm halo).
    pub population: u32,
    pub has_oathgate: bool,
    pub seed: u32,
}

/// A major trade road or imperial highway connecting settlements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoadSpline {
    pub name: String,
    /// Width in metres (10..24 m for imperial paved roads, 4..8 m for regional roads).
    pub width_m: f32,
    pub paved: bool,
    /// Polyline waypoints in world metres.
    pub points: Vec<DVec2>,
}

/// Where a verified river terminates downstream.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub enum RiverMouth {
    /// Empties into the ocean at sea level.
    Ocean,
    /// Empties into the Purelake inland sea.
    Purelake,
    /// Joins another river (`WorldPack::rivers[parent_idx]`) at a verified 3D confluence.
    Confluence(u32),
    /// Falls into the chasms of the Shattered Plains.
    Chasm,
}

/// A river or tributary in `WorldPack`, never rising downstream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RiverSpline {
    pub name: String,
    /// Reference / mouth width in metres.
    pub width_m: f32,
    /// Ordered waypoints from headwater (index 0) to mouth/confluence (last index).
    pub points: Vec<DVec2>,
    /// Monotonically non-increasing water surface elevation (metres) at each waypoint.
    pub heights_m: Vec<f32>,
    /// Hydraulically derived channel width (metres) at each waypoint (grows downstream).
    pub widths_m: Vec<f32>,
    /// Strahler stream order (`1` = headwater tributary .. `5+` = continental river).
    pub strahler: u8,
    /// Verified downstream outlet (Ocean, Purelake, or parent river confluence).
    pub mouth: RiverMouth,
}

/// Metadata for a canonical political / ecological nation on Roshar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NationMeta {
    pub id: u16,
    pub slug: String,
    pub name: String,
    pub primary_biome: Biome,
    /// Approximate population density (people per km²; 0.2 for Frostlands, 60+ for Alethkar/Azir/Shinovar).
    pub pop_density: f32,
    /// Highstorm exposure 0.0 (Shinovar sheltered) .. 1.0 (New Natanan / Shattered Plains).
    pub storm_exposure: f32,
    /// Architectural tint RGB (linear).
    pub arch_tint: [f32; 3],
    /// Canonical centre coordinate in world metres.
    pub center: DVec2,
}

/// Always-loaded LOD 0 representation of one `262,144 m` square Region.
///
/// Kept tiny so all 240 regions fit in a few megabytes and render simultaneously
/// at all times from orbital views down to the distant horizon on the ground.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionLod0 {
    pub id: NodeId,
    /// Dominant nation id (`NationMeta::id`).
    pub nation_id: u16,
    pub dominant_biome: Biome,
    /// `LOD0_VERTS × LOD0_VERTS` (`17 × 17`) elevation samples in metres (row-major, south-to-north, west-to-east).
    pub heights: Vec<f32>,
    /// `LOD0_COVER_SIDE × LOD0_COVER_SIDE` (`32 × 32`) ground cover materials.
    pub cover: Vec<Ground>,
    /// `LOD0_COVER_SIDE × LOD0_COVER_SIDE` (`32 × 32`) biome ids.
    pub biomes: Vec<Biome>,
    /// `LOD0_COVER_SIDE × LOD0_COVER_SIDE` (`32 × 32`) population density `0..255` (log-scaled).
    pub population: Vec<u8>,
    /// `LOD0_COVER_SIDE × LOD0_COVER_SIDE` (`32 × 32`) storm exposure `0..255`.
    pub storm_exposure: Vec<u8>,
    /// Min/max elevation in metres for frustum culling and skirt sizing.
    pub min_z: f32,
    pub max_z: f32,
}

/// Hand-authored modification / human habitation override.
///
/// Applied in Layer 3 on top of geological & biological generation: can level ground where it has
/// `flatten` entries, change surface cover, clear flora in a radius/box, and place custom buildings/props.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpotOverride {
    pub name: String,
    pub center: DVec2,
    pub radius_m: f32,
    /// The only places where the generator levels ground.
    pub flatten: Vec<Flatten>,
    /// Optional ground cover to paint inside the cleared footprint.
    pub ground: Option<Ground>,
    /// Whether natural flora is felled/cleared inside this spot.
    pub clear_flora: bool,
    /// Hand-placed solids relative to `center`, with `z` relative to the terrain.
    pub solids: Vec<Solid>,
    /// Hand-placed running water.
    pub streams: Vec<Stream>,
    pub effects: Vec<Effect>,
    pub ships: Vec<Ship>,
    /// Portable bridges.
    pub bridges: Vec<Strip>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum EffectKind {
    Smoke = 0,
    Fire = 1,
    Embers = 2,
    Dust = 3,
    Stormlight = 4,
    Voidlight = 5,
    /// Strikes again and again.
    Lightning = 6,
    /// Motes of light that wander about: lifespren and their like.
    Spren = 7,
    /// Clouds that stand around the place in a ring of this radius, down to the ground.
    Storm = 8,
}

impl EffectKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        [
            Self::Smoke,
            Self::Fire,
            Self::Embers,
            Self::Dust,
            Self::Stormlight,
            Self::Voidlight,
            Self::Lightning,
            Self::Spren,
            Self::Storm,
        ]
        .get(v as usize)
        .copied()
    }
}

/// Something that moves by itself: smoke, flames, a glow. Has no body and casts no shadow.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: EffectKind,
    /// Relative to the centre of the spot, `z` above the ground at that point.
    pub pos: Vec3,
    /// Size of the source.
    pub radius_m: f32,
    /// How high it goes.
    pub height_m: f32,
    /// Density or brightness, normally 1.
    pub strength: f32,
    /// Colour of smoke, dust and lightning.
    pub tint: [f32; 3],
}

/// A ribbon of running water: level stretches flow, steep ones fall.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stream {
    /// `x, y` relative to the spot centre, `z` above the ground under the first point, and the
    /// width, all in metres; source first.
    pub points: Vec<Vec4>,
}

/// Street plan of a city that is built after a map. Positions are metres from `center`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct CityPlan {
    /// Name of the settlement whose generic city this replaces.
    pub settlement: String,
    pub center: DVec2,
    /// Course of the city wall, clockwise.
    pub wall: Vec<Vec2>,
    /// Gates on the wall.
    pub gates: Vec<Vec2>,
    /// Open ground that keeps its plants.
    pub parks: Vec<Vec<Vec2>>,
    /// Outlines of cleared ground of another kind, also outside the walls.
    pub grounds: Vec<(Vec<Vec2>, Ground)>,
    /// Place and radius.
    pub temples: Vec<Vec3>,
    /// Outlines of the built-up blocks between the streets, anticlockwise.
    pub blocks: Vec<Vec<Vec2>>,
    /// Quarters that the world generator divides into blocks, where there is no map to trace.
    pub wards: Vec<Ward>,
    pub windblades: Vec<Windblade>,
    /// The wall only stands along its course from the first of these points to the second.
    pub wall_ends: Option<[Vec2; 2]>,
    /// Walls that hold up the ground above them.
    pub terraces: Vec<Terrace>,
    pub stairs: Vec<Strip>,
    /// Timber jetties a little above the water.
    pub piers: Vec<Strip>,
    pub civics: Vec<Civic>,
    pub style: CityStyle,
}

/// A building or place that a town has one of.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Civic {
    pub kind: CivicKind,
    pub pos: Vec2,
    /// Where its front looks.
    pub yaw: f32,
    /// 1 for a small town.
    pub size: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[repr(u8)]
pub enum CivicKind {
    /// A square with a cistern and stalls.
    Market = 0,
    /// A low temple of stone with its back to the storms.
    Chapel = 1,
    /// The house of the citylord behind a wall.
    Manor = 2,
    /// A domed hall behind an arcade.
    Hall = 3,
    Oathgate = 4,
}

impl CivicKind {
    pub const ALL: [Self; 5] = [
        Self::Market,
        Self::Chapel,
        Self::Manor,
        Self::Hall,
        Self::Oathgate,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }

    /// Half the ground that one of size 1 stands on: along its front, and from front to back.
    pub fn half_m(self) -> Vec2 {
        match self {
            Self::Market => Vec2::splat(24.0),
            Self::Chapel => Vec2::new(10.0, 14.0),
            Self::Manor => Vec2::new(23.0, 19.0),
            Self::Hall => Vec2::new(17.0, 15.0),
            Self::Oathgate => Vec2::splat(31.0),
        }
    }
}

/// A camp inside a crater, a ring of broken rock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Warcamp {
    pub name: String,
    pub center: DVec2,
    /// Of the crest of the ring.
    pub radius_m: f32,
    /// Height of the ring.
    pub rim_m: f32,
    /// Directions, radians. The first leads to the enemy.
    pub gates: Vec<f32>,
    pub tint: [f32; 3],
    /// 1 is in line, 0 a mess.
    pub order: f32,
    /// Blocks of bridge crews.
    pub crews: u32,
    pub seed: u32,
}

/// A quarter of a city.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ward {
    pub outline: Vec<Vec2>,
    /// Direction of its longer streets, radians.
    pub yaw: f32,
    /// Length and depth of a block.
    pub block_m: Vec2,
    pub street_m: f32,
    /// Added to the storeys of its houses.
    pub taller: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Terrace {
    pub line: Vec<Vec2>,
    /// Of the parapet above the upper ground.
    pub parapet_m: f32,
}

/// Something straight with a width.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Strip {
    pub from: Vec2,
    pub to: Vec2,
    pub half_m: f32,
}

/// How a city is built.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CityStyle {
    /// Colours of the houses and their roofs, picked at random.
    pub houses: Vec<[f32; 3]>,
    pub roofs: Vec<[f32; 3]>,
    /// Shares of flat, gabled, hipped and domed roofs.
    pub roof_kinds: [f32; 4],
    /// Shares of houses with one to four storeys.
    pub storeys: [f32; 4],
    /// Of the houses, how many have a roof that slopes to the east and lets the storms pass over it instead.
    pub lee: f32,
    /// Height of a roof for each metre of half its width, on average.
    pub pitch: f32,
    /// 0 without a wall.
    pub wall_height_m: f32,
    pub wall_tint: [f32; 3],
    /// The wall stands on a crown of striated rock.
    pub wall_rock: bool,
    pub banner: [f32; 3],
    /// Farms and roadside houses outside.
    pub farms: bool,
    /// Share of the houses that burnt out and were never rebuilt.
    pub burnt: f32,
    /// Least and greatest width of a house, and how deep it may be.
    pub plot_m: [f32; 2],
    pub depth_m: f32,
    /// Share of the domes on houses that are bronze.
    pub bronze_domes: f32,
    /// `Material::Facade` or `Lattice`.
    pub front: Material,
    /// Colours of the awnings before houses and on flat roofs; none without any.
    pub cloth: Vec<[f32; 3]>,
}

impl Default for CityStyle {
    /// Kholinar.
    fn default() -> Self {
        Self {
            houses: vec![
                [0.86, 0.80, 0.70],
                [0.74, 0.66, 0.56],
                [0.92, 0.88, 0.80],
                [0.80, 0.62, 0.46],
                [0.66, 0.62, 0.60],
                [0.88, 0.74, 0.54],
                [0.70, 0.50, 0.40],
                [0.62, 0.66, 0.68],
            ],
            roofs: vec![
                [0.72, 0.78, 0.86],
                [0.98, 0.70, 0.54],
                [0.86, 0.78, 0.68],
                [0.62, 0.66, 0.74],
                [1.05, 0.62, 0.44],
                [0.66, 0.78, 0.74],
            ],
            roof_kinds: [0.30, 0.48, 0.19, 0.03],
            storeys: [0.0, 0.16, 0.64, 0.20],
            pitch: 0.95,
            wall_height_m: 19.0,
            wall_tint: [0.80, 0.77, 0.73],
            wall_rock: true,
            banner: [0.10, 0.20, 0.62],
            farms: true,
            burnt: 0.0,
            lee: 0.0,
            plot_m: [6.2, 11.0],
            depth_m: 10.5,
            bronze_domes: 0.0,
            front: Material::Facade,
            cloth: Vec::new(),
        }
    }
}

/// A ship at anchor or under sail on the sea.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ship {
    /// Relative to the spot.
    pub pos: Vec2,
    pub yaw: f32,
    pub length_m: f32,
    /// Sails are set, not furled.
    pub sails: bool,
    /// Of the sails.
    pub tint: [f32; 3],
}

/// A fin of layered rock standing in a city.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Windblade {
    pub crest: Vec<Vec2>,
    pub half_m: f32,
    pub height_m: f32,
}

/// Outline of a levelled area, in metres around its centre.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FlattenShape {
    Circle { radius_m: f32 },
    Box { half: Vec2, yaw: f32 },
    Polygon(Vec<Vec2>),
}

/// Height of a levelled area.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum FlattenHeight {
    /// Natural ground at the centre of the entry, plus an offset.
    Ground(f32),
    Absolute(f32),
}

/// One authored levelled area of a spot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Flatten {
    pub shape: FlattenShape,
    /// Relative to the spot centre.
    pub center: Vec2,
    /// Width outside the outline over which the level blends back into the natural ground.
    pub feather_m: f32,
    pub height: FlattenHeight,
    /// `height` resolved against the natural ground by the world build.
    pub level_m: f32,
}

impl FlattenShape {
    /// Signed distance of `p`, relative to the shape's centre; negative inside.
    pub fn distance(&self, p: Vec2) -> f32 {
        match self {
            Self::Circle { radius_m } => p.length() - radius_m,
            Self::Box { half, yaw } => {
                let q = Vec2::from_angle(-yaw).rotate(p).abs() - *half;
                q.max(Vec2::ZERO).length() + q.max_element().min(0.0)
            }
            Self::Polygon(pts) => polygon_distance(pts, p),
        }
    }

    /// Radius of a circle around the centre that covers it.
    pub fn reach_m(&self) -> f32 {
        match self {
            Self::Circle { radius_m } => *radius_m,
            Self::Box { half, .. } => half.length(),
            Self::Polygon(pts) => pts.iter().map(|p| p.length()).fold(0.0, f32::max),
        }
    }
}

impl Flatten {
    /// Weight `0..1` of the level at `p`, relative to the spot centre.
    pub fn weight(&self, p: Vec2) -> f32 {
        let outside = self.shape.distance(p - self.center);
        if outside <= 0.0 {
            return 1.0;
        }
        let t = 1.0 - (outside / self.feather_m.max(0.01)).min(1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Radius around `center` beyond which `weight` is zero.
    pub fn reach_m(&self) -> f32 {
        self.feather_m + self.shape.reach_m()
    }
}

/// Signed distance to a simple polygon, negative inside.
pub fn polygon_distance(pts: &[Vec2], p: Vec2) -> f32 {
    let mut d2 = f32::MAX;
    let mut inside = false;
    for (i, &a) in pts.iter().enumerate() {
        let b = pts[(i + 1) % pts.len()];
        let (e, w) = (b - a, p - a);
        let t = (w.dot(e) / e.length_squared().max(1e-9)).clamp(0.0, 1.0);
        d2 = d2.min((w - e * t).length_squared());
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    if inside { -d2.sqrt() } else { d2.sqrt() }
}

/// Encoded base terrain (`roshar_gen::base_terrain`) and the settings needed to sample it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerrainPack {
    /// Empty when the world was built without a solved base.
    pub base: Vec<u8>,
    /// Centre and radius (km) of flat country.
    pub plains: Vec<(DVec2, f64)>,
    pub shattered_center: DVec2,
    pub shattered_radius_km: f64,
    pub shattered_elevation_m: f32,
    pub shattered_relief_m: f32,
}

/// Data a consumer derives from the pack once and keeps with it. Never encoded.
#[derive(Clone, Default)]
pub struct Derived(std::sync::OnceLock<std::sync::Arc<dyn std::any::Any + Send + Sync>>);

impl Derived {
    pub fn get_or_init<T: Send + Sync + 'static>(&self, f: impl FnOnce() -> T) -> &T {
        self.0
            .get_or_init(|| std::sync::Arc::new(f()))
            .downcast_ref()
            .expect("one derived type per world pack")
    }
}

impl std::fmt::Debug for Derived {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Derived({})",
            if self.0.get().is_some() {
                "set"
            } else {
                "unset"
            }
        )
    }
}

/// Macro landmark silhouette rendered even at orbital/regional LODs (e.g. Urithiru spire).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacroLandmark {
    pub name: String,
    pub pos: DVec3,
    pub solids: Vec<Solid>,
}

/// The master compiled Roshar world pack (`world/build/roshar.world`).
#[derive(Clone, Debug)]
pub struct WorldPack {
    pub seed: u64,
    pub nations: Vec<NationMeta>,
    /// Exactly `REGION_COUNT` (`240`) LOD 0 regions in row-major `(y * REGION_COLS + x)` order.
    pub regions: Vec<RegionLod0>,
    pub settlements: Vec<Settlement>,
    pub roads: Vec<RoadSpline>,
    /// Ways for carts through the towns, found between their houses.
    pub streets: Vec<RoadSpline>,
    pub rivers: Vec<RiverSpline>,
    pub spots: Vec<SpotOverride>,
    pub landmarks: Vec<MacroLandmark>,
    pub cities: Vec<CityPlan>,
    pub warcamps: Vec<Warcamp>,
    pub lore: Lore,
    pub terrain: TerrainPack,
    pub scenes: Vec<Scene>,
    /// Index of the scene that this world shows, if any.
    pub scene: Option<usize>,
    /// Which of the places that changed for good are shown as they were before.
    pub era: Era,
    pub derived: Derived,
}

impl WorldPack {
    /// The same world while one of its scenes takes place, or without any.
    pub fn with_scene(&self, scene: Option<usize>) -> Self {
        Self {
            scene: scene.filter(|&i| i < self.scenes.len()),
            ..self.clone()
        }
    }

    pub fn active_scene(&self) -> Option<&Scene> {
        self.scenes.get(self.scene?)
    }

    /// Everything authored, that of the active scene last.
    pub fn all_spots(&self) -> impl Iterator<Item = &SpotOverride> {
        self.spots
            .iter()
            .chain(self.active_scene().map(|s| &s.place))
    }

    /// One clamped lookup for the region and its local coordinates.
    /// The clamped inputs are non-negative, so truncation gives the floor.
    #[inline]
    fn locate(&self, world_xy: DVec2) -> (&RegionLod0, f64, f64) {
        let wx = world_xy.x.clamp(0.0, WORLD_WIDTH_M - 1.0);
        let wy = world_xy.y.clamp(0.0, WORLD_HEIGHT_M - 1.0);
        let rx = ((wx / REGION_SIZE_M) as u32).min(REGION_COLS - 1);
        let ry = ((wy / REGION_SIZE_M) as u32).min(REGION_ROWS - 1);
        let region = &self.regions[(ry * REGION_COLS + rx) as usize];

        let lx = (wx - rx as f64 * REGION_SIZE_M) / REGION_SIZE_M;
        let ly = (wy - ry as f64 * REGION_SIZE_M) / REGION_SIZE_M;
        (region, lx, ly)
    }

    /// Sample macro height (metres) anywhere on Roshar by bilinear interpolation of LOD 0 grids.
    pub fn sample_macro_height(&self, world_xy: DVec2) -> f32 {
        self.sample_macro_height_and_nation(world_xy).0
    }

    /// The terrain sampler needs the region identifier with the elevation,
    /// but reads its own smoothly blended cover across region boundaries.
    pub fn sample_macro_height_and_nation(&self, world_xy: DVec2) -> (f32, u16) {
        let (region, lx, ly) = self.locate(world_xy);
        let gx = lx * LOD0_QUADS as f64;
        let gy = ly * LOD0_QUADS as f64;
        let x0 = (gx as usize).min(LOD0_QUADS as usize - 1);
        let y0 = (gy as usize).min(LOD0_QUADS as usize - 1);
        let fx = (gx - x0 as f64) as f32;
        let fy = (gy - y0 as f64) as f32;

        let idx = |x: usize, y: usize| y * LOD0_VERTS + x;
        let h00 = region.heights[idx(x0, y0)];
        let h10 = region.heights[idx(x0 + 1, y0)];
        let h01 = region.heights[idx(x0, y0 + 1)];
        let h11 = region.heights[idx(x0 + 1, y0 + 1)];
        let lo = h00 + (h10 - h00) * fx;
        let hi = h01 + (h11 - h01) * fx;
        (lo + (hi - lo) * fy, region.nation_id)
    }

    /// Sample macro cover, biome, population (`0..1`), and storm exposure (`0..1`).
    pub fn sample_macro_cell(&self, world_xy: DVec2) -> (Ground, Biome, f32, f32, u16) {
        let (region, lx, ly) = self.locate(world_xy);
        let cx = ((lx * LOD0_COVER_SIDE as f64) as usize).min(LOD0_COVER_SIDE as usize - 1);
        let cy = ((ly * LOD0_COVER_SIDE as f64) as usize).min(LOD0_COVER_SIDE as usize - 1);
        let i = cy * LOD0_COVER_SIDE as usize + cx;
        (
            region.cover[i],
            region.biomes[i],
            region.population[i] as f32 / 255.0,
            region.storm_exposure[i] as f32 / 255.0,
            region.nation_id,
        )
    }

    pub fn region(&self, rx: u32, ry: u32) -> &RegionLod0 {
        &self.regions[(ry * REGION_COLS + rx) as usize]
    }
}

/// High-detail generated or precompiled data for one quadtree node (`LOD 1..=12`).
///
/// Produced by `roshar-gen` (either offline into a `.zone` pack or on demand during zoom).
#[derive(Clone, Debug)]
pub struct ZonePack {
    pub id: NodeId,
    /// `NODE_VERTS × NODE_VERTS` (`33 × 33`) elevation samples in metres.
    pub heights: Vec<f32>,
    /// `NODE_QUADS × NODE_QUADS` (`32 × 32`) surface ground cover per cell.
    pub cover: Vec<Ground>,
    /// `NODE_QUADS × NODE_QUADS` (`32 × 32`) biome per cell.
    pub biomes: Vec<Biome>,
    /// `NODE_VERTS × NODE_VERTS` (`33 × 33`) canopy/flora shade `[0..255]` (for distant canopy shell).
    pub canopy: Vec<u8>,
    /// `NODE_QUADS × NODE_QUADS` (`32 × 32`) hydrological wetness / storm-runoff flow `[0..255]`.
    pub wetness: Vec<u8>,
    /// `NODE_VERTS × NODE_VERTS` (`33 × 33`) continuous signed shore distance
    /// (`-16 m` dry land = `0`, `0 m` exact shoreline = `128`, `+16 m` open water = `255`),
    /// uploaded to a hardware bilinear-filtered texture for razor-smooth shorelines.
    pub shore_sdf: Vec<u8>,
    /// `NODE_VERTS × NODE_VERTS` (`33 × 33`) true downstream rapids/gradient intensity `[0..255]`
    /// (`0` on calm flat rivers/lakes, high only on steep downhill rapids/cascades).
    pub water_flow: Vec<u8>,
    pub min_z: f32,
    pub max_z: f32,
}
