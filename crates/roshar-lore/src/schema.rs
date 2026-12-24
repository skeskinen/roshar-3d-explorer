//! Declarative TOML schemas for `world/world.toml`, `world/regions/*.toml`,
//! and `world/spots/*.toml`, converting into `roshar-pack` structs.

use anyhow::{Context, Result, bail};
use glam::{DVec2, DVec3, Quat, Vec2, Vec3, Vec4};
use roshar_pack::{
    Biome, CityPlan, CityStyle, Civic, CivicKind, Effect, EffectKind, Flatten, FlattenHeight,
    FlattenShape, Ground, MacroLandmark, Material, NationMeta, RoadSpline, Settlement,
    SettlementKind, Shape, Ship, Solid, SpotOverride, Stream, Strip, Terrace, Warcamp, Ward,
    Windblade,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct WorldFile {
    pub seed: u64,
    #[serde(default)]
    pub settlements: Vec<SettlementDef>,
    #[serde(default)]
    pub roads: Vec<RoadDef>,
    #[serde(default)]
    pub landmarks: Vec<LandmarkDef>,
}

#[derive(Debug, Deserialize)]
pub struct RegionFile {
    pub id: u16,
    pub slug: String,
    pub name: String,
    pub primary_biome: String,
    pub pop_density: f32,
    pub storm_exposure: f32,
    pub arch_tint: [f32; 3],
    pub center: [f64; 2],
}

#[derive(Debug, Deserialize)]
pub struct SettlementDef {
    pub name: String,
    pub region_id: u16,
    pub pos: [f64; 2],
    pub kind: String,
    pub population: u32,
    #[serde(default)]
    pub has_oathgate: bool,
    pub seed: u32,
}

#[derive(Debug, Deserialize)]
pub struct RoadDef {
    pub name: String,
    pub width_m: f32,
    #[serde(default)]
    pub paved: bool,
    pub points: Vec<[f64; 2]>,
}

#[derive(Debug, Deserialize)]
pub struct SpotFile {
    #[serde(default)]
    pub spots: Vec<SpotDef>,
    #[serde(default)]
    pub landmarks: Vec<LandmarkDef>,
}

#[derive(Debug, Deserialize)]
pub struct SpotDef {
    pub name: String,
    pub center: [f64; 2],
    pub radius_m: f32,
    #[serde(default)]
    pub flatten: Vec<FlattenDef>,
    #[serde(default)]
    pub ground: Option<String>,
    #[serde(default = "default_true")]
    pub clear_flora: bool,
    #[serde(default)]
    pub solids: Vec<SolidDef>,
    #[serde(default)]
    pub streams: Vec<StreamDef>,
    #[serde(default)]
    pub effects: Vec<EffectDef>,
    #[serde(default)]
    pub ships: Vec<ShipDef>,
    /// Portable ones, from rim to rim.
    #[serde(default)]
    pub bridges: Vec<StripDef>,
}

/// `world/warcamps.toml`
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarcampFile {
    pub camps: Vec<WarcampDef>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarcampDef {
    pub name: String,
    pub pos: DVec2,
    pub radius_m: f32,
    #[serde(default = "rim_height")]
    pub rim_m: f32,
    pub gates_deg: Vec<f32>,
    pub tint: [f32; 3],
    pub order: f32,
    #[serde(default)]
    pub crews: u32,
}

fn rim_height() -> f32 {
    27.0
}

impl WarcampDef {
    pub fn into_camp(self, seed: u32) -> Result<Warcamp> {
        if self.gates_deg.is_empty() || !(200.0..900.0).contains(&self.radius_m) {
            bail!("warcamp '{}' needs a gate and a sensible size", self.name);
        }
        Ok(Warcamp {
            name: self.name,
            center: self.pos,
            radius_m: self.radius_m,
            rim_m: self.rim_m,
            gates: self.gates_deg.iter().map(|g| g.to_radians()).collect(),
            tint: self.tint,
            order: self.order.clamp(0.0, 1.0),
            crews: self.crews,
            seed,
        })
    }
}

/// `[[spots.ships]]` and `[[ships]]` of scenes: a ship on the sea.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShipDef {
    pub pos: Vec2,
    /// Where the bow points, anticlockwise from east.
    pub yaw_deg: f32,
    #[serde(default = "ship_length")]
    pub length_m: f32,
    /// Under sail instead of at anchor.
    #[serde(default)]
    pub sails: bool,
    /// Of the sails.
    #[serde(default = "ship_tint")]
    pub tint: [f32; 3],
}

fn ship_length() -> f32 {
    32.0
}

fn ship_tint() -> [f32; 3] {
    [0.90, 0.86, 0.76]
}

impl ShipDef {
    pub fn into_ship(self) -> Ship {
        Ship {
            pos: self.pos,
            yaw: self.yaw_deg.to_radians(),
            length_m: self.length_m,
            sails: self.sails,
            tint: self.tint,
        }
    }
}

/// `world/cities/*.toml`: see `CityPlan`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CityFile {
    pub settlement: String,
    pub wall: Vec<Vec2>,
    #[serde(default)]
    pub wall_ends: Option<[Vec2; 2]>,
    pub gates: Vec<Vec2>,
    #[serde(default)]
    pub parks: Vec<Vec<Vec2>>,
    #[serde(default)]
    pub grounds: Vec<GroundDef>,
    #[serde(default)]
    pub temples: Vec<Vec3>,
    #[serde(default)]
    pub blocks: Vec<Vec<Vec2>>,
    #[serde(default)]
    pub wards: Vec<WardDef>,
    #[serde(default)]
    pub windblades: Vec<WindbladeDef>,
    #[serde(default)]
    pub terraces: Vec<TerraceDef>,
    #[serde(default)]
    pub stairs: Vec<StripDef>,
    #[serde(default)]
    pub piers: Vec<StripDef>,
    #[serde(default)]
    pub civics: Vec<CivicDef>,
    #[serde(default)]
    pub style: CityStyle,
}

/// `[[civics]]`: a `Market`, `Chapel`, `Manor`, `Hall` or `Oathgate`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CivicDef {
    pub kind: CivicKind,
    pub pos: Vec2,
    #[serde(default)]
    pub yaw_deg: f32,
    #[serde(default = "one")]
    pub size: f32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundDef {
    pub outline: Vec<Vec2>,
    pub ground: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WardDef {
    /// Anticlockwise.
    pub outline: Vec<Vec2>,
    /// Direction of the longer streets, anticlockwise from east.
    #[serde(default)]
    pub streets_deg: f32,
    #[serde(default = "ward_block")]
    pub block_m: Vec2,
    #[serde(default = "ward_street")]
    pub street_m: f32,
    #[serde(default)]
    pub taller: f32,
}

fn ward_block() -> Vec2 {
    Vec2::new(58.0, 27.0)
}

fn ward_street() -> f32 {
    6.0
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerraceDef {
    pub line: Vec<Vec2>,
    #[serde(default = "one")]
    pub parapet_m: f32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StripDef {
    pub from: Vec2,
    pub to: Vec2,
    #[serde(default = "strip_half")]
    pub half_m: f32,
}

impl StripDef {
    pub fn into_strip(self) -> Strip {
        Strip {
            from: self.from,
            to: self.to,
            half_m: self.half_m,
        }
    }
}

fn strip_half() -> f32 {
    3.0
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindbladeDef {
    /// Line of the crest.
    pub points: Vec<Vec2>,
    pub half_m: f32,
    pub height_m: f32,
}

impl CityFile {
    pub fn into_plan(self, settlements: &[Settlement]) -> Result<CityPlan> {
        let Some(site) = settlements.iter().find(|s| s.name == self.settlement) else {
            bail!("city plan for unknown settlement '{}'", self.settlement);
        };
        let areas = self.blocks.iter().chain(&self.parks).chain([&self.wall]);
        let style = &self.style;
        if style.houses.is_empty() || style.roofs.is_empty() {
            bail!("city plan of '{}' needs colours", self.settlement);
        }
        if (areas
            .into_iter()
            .chain(self.wards.iter().map(|w| &w.outline)))
        .any(|a| a.len() < 3)
            || self.terraces.iter().any(|t| t.line.len() < 2)
            || (self.wards.iter()).any(|w| w.block_m.min_element() < 12.0)
            || self.windblades.iter().any(|b| b.points.len() < 2)
        {
            bail!(
                "city plan of '{}' has a degenerate outline",
                self.settlement
            );
        }
        Ok(CityPlan {
            center: site.pos,
            settlement: self.settlement,
            wall: self.wall,
            gates: self.gates,
            parks: self.parks,
            grounds: (self.grounds.into_iter())
                .map(|g| Ok((g.outline, parse_ground(&g.ground)?)))
                .collect::<Result<_>>()?,
            temples: self.temples,
            blocks: self.blocks,
            wards: (self.wards.into_iter())
                .map(|w| Ward {
                    outline: w.outline,
                    yaw: w.streets_deg.to_radians(),
                    block_m: w.block_m,
                    street_m: w.street_m,
                    taller: w.taller,
                })
                .collect(),
            wall_ends: self.wall_ends,
            terraces: (self.terraces.into_iter())
                .map(|t| Terrace {
                    line: t.line,
                    parapet_m: t.parapet_m,
                })
                .collect(),
            stairs: self.stairs.into_iter().map(StripDef::into_strip).collect(),
            piers: self.piers.into_iter().map(StripDef::into_strip).collect(),
            civics: (self.civics.into_iter())
                .map(|c| Civic {
                    kind: c.kind,
                    pos: c.pos,
                    yaw: c.yaw_deg.to_radians(),
                    size: c.size,
                })
                .collect(),
            style: self.style,
            windblades: (self.windblades.into_iter())
                .map(|b| Windblade {
                    crest: b.points,
                    half_m: b.half_m,
                    height_m: b.height_m,
                })
                .collect(),
        })
    }
}

/// `[[spots.streams]]`: running water over hand-placed geometry.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamDef {
    /// `x, y` from the spot centre, `z` above the ground under the first point, width; source first.
    pub points: Vec<[f32; 4]>,
}

/// `[[spots.effects]]`: something without a body that moves by itself.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectDef {
    /// `smoke`, `fire`, `embers`, `dust`, `stormlight`, `voidlight`, `lightning`, `spren`, `storm`
    /// (a ring of clouds with this radius) or `blaze` for a
    /// fire with its smoke and embers.
    pub kind: String,
    /// `z` above the ground.
    pub pos: Vec3,
    /// Of the source.
    pub radius_m: f32,
    /// How high it goes. For a blaze that of the flames; its smoke goes 14 times as high.
    pub height_m: f32,
    #[serde(default = "one")]
    pub strength: f32,
    /// Colour of smoke, dust, lightning and Stormlight.
    pub tint: Option<[f32; 3]>,
}

fn one() -> f32 {
    1.0
}

impl EffectDef {
    /// Adds itself, or its parts, to `out`.
    pub fn build(self, out: &mut Vec<Effect>) -> Result<()> {
        use EffectKind::*;
        if !(self.radius_m > 0.0 && self.height_m > 0.0 && self.strength > 0.0) {
            bail!("an effect needs a radius, height and strength above zero");
        }
        let (h, r) = (self.height_m, self.radius_m);
        // Kind, radius, height, strength.
        let parts = match self.kind.as_str() {
            "smoke" => vec![(Smoke, r, h, 1.0)],
            "fire" => vec![(Fire, r, h, 1.0)],
            "embers" => vec![(Embers, r, h, 1.0)],
            "dust" => vec![(Dust, r, h, 1.0)],
            "stormlight" => vec![(Stormlight, r, h, 1.0)],
            "voidlight" => vec![(Voidlight, r, h, 1.0)],
            "lightning" => vec![(Lightning, r, h, 1.0)],
            "spren" => vec![(Spren, r, h, 1.0)],
            "storm" => vec![(Storm, r, h, 1.0)],
            "blaze" => vec![
                (Smoke, r, h * 14.0, 1.0),
                (Fire, r, h, 1.0),
                (Embers, r, h * 3.0, 1.0),
            ],
            other => bail!("unknown effect '{other}'"),
        };
        out.extend(parts.into_iter().map(|(kind, radius_m, height_m, share)| {
            let tint = match kind {
                Dust => [0.42, 0.34, 0.25],
                Lightning => [0.55, 0.75, 1.60],
                Stormlight => [0.29, 0.52, 1.0],
                Spren => [0.30, 1.0, 0.32],
                Storm => [0.23, 0.25, 0.30],
                _ => [0.085, 0.080, 0.078],
            };
            Effect {
                kind,
                pos: self.pos,
                radius_m,
                height_m,
                strength: self.strength * share,
                tint: self.tint.unwrap_or(tint),
            }
        }));
        Ok(())
    }
}

pub fn build_effects(defs: Vec<EffectDef>) -> Result<Vec<Effect>> {
    let mut out = Vec::new();
    for def in defs {
        def.build(&mut out)?;
    }
    Ok(out)
}

/// `[[spots.flatten]]`: an area levelled for hand-placed geometry.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlattenDef {
    /// `circle`, `box` or `polygon`.
    pub shape: String,
    /// Relative to the spot centre, metres. Ground height is taken here.
    #[serde(default)]
    pub center: [f32; 2],
    pub radius_m: Option<f32>,
    pub half: Option<[f32; 2]>,
    #[serde(default)]
    pub yaw_deg: f32,
    /// Polygon corners relative to `center`.
    pub points: Option<Vec<[f32; 2]>>,
    pub feather_m: f32,
    #[serde(default)]
    pub height: FlattenHeightDef,
    /// Added to the ground height.
    pub offset_m: Option<f32>,
}

/// `"ground"` or an absolute elevation in metres.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum FlattenHeightDef {
    Named(String),
    Absolute(f32),
}

impl Default for FlattenHeightDef {
    fn default() -> Self {
        Self::Named("ground".into())
    }
}

pub fn shape(
    name: &str,
    radius_m: Option<f32>,
    half: Option<[f32; 2]>,
    yaw_deg: f32,
    points: Option<Vec<[f32; 2]>>,
) -> Result<FlattenShape> {
    Ok(match (name, radius_m, half, points) {
        ("circle", Some(radius_m), None, None) => FlattenShape::Circle { radius_m },
        ("box", None, Some(half), None) => FlattenShape::Box {
            half: Vec2::from_array(half),
            yaw: yaw_deg.to_radians(),
        },
        ("polygon", None, None, Some(p)) if p.len() >= 3 => {
            FlattenShape::Polygon(p.into_iter().map(Vec2::from_array).collect())
        }
        _ => bail!(
            "expected shape = \"circle\" with radius_m, \"box\" with half, \
             or \"polygon\" with at least 3 points"
        ),
    })
}

impl FlattenDef {
    pub fn into_flatten(self) -> Result<Flatten> {
        let shape = shape(
            &self.shape,
            self.radius_m,
            self.half,
            self.yaw_deg,
            self.points,
        )?;
        let height = match (self.height, self.offset_m) {
            (FlattenHeightDef::Named(s), o) if s == "ground" => {
                FlattenHeight::Ground(o.unwrap_or(0.0))
            }
            (FlattenHeightDef::Absolute(z), None) => FlattenHeight::Absolute(z),
            _ => bail!("height must be \"ground\" (optionally with offset_m) or metres"),
        };
        Ok(Flatten {
            shape,
            center: Vec2::from_array(self.center),
            feather_m: self.feather_m,
            height,
            level_m: 0.0,
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct LandmarkDef {
    pub name: String,
    pub pos: [f64; 3],
    #[serde(default)]
    pub solids: Vec<SolidDef>,
}

#[derive(Debug, Deserialize)]
pub struct SolidDef {
    pub pos: [f32; 3],
    /// Optional Euler yaw in degrees (around +Z up) for human-friendly authoring.
    #[serde(default)]
    pub yaw_deg: f32,
    /// Optional pitch in degrees (around +Y).
    #[serde(default)]
    pub pitch_deg: f32,
    /// Optional roll in degrees (around +X).
    #[serde(default)]
    pub roll_deg: f32,
    pub half: [f32; 3],
    pub shape: String,
    pub material: String,
    #[serde(default = "default_tint")]
    pub tint: [f32; 3],
    #[serde(default = "default_min_lod")]
    pub min_lod: u8,
}

fn default_true() -> bool {
    true
}

fn default_tint() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_min_lod() -> u8 {
    8
}

impl RegionFile {
    pub fn into_meta(self) -> Result<NationMeta> {
        Ok(NationMeta {
            id: self.id,
            slug: self.slug,
            name: self.name,
            primary_biome: parse_biome(&self.primary_biome)?,
            pop_density: self.pop_density,
            storm_exposure: self.storm_exposure,
            arch_tint: self.arch_tint,
            center: DVec2::new(self.center[0], self.center[1]),
        })
    }
}

impl SettlementDef {
    pub fn into_settlement(self) -> Result<Settlement> {
        Ok(Settlement {
            name: self.name,
            region_id: self.region_id,
            pos: DVec2::new(self.pos[0], self.pos[1]),
            kind: parse_settlement_kind(&self.kind)?,
            population: self.population,
            has_oathgate: self.has_oathgate,
            seed: self.seed,
        })
    }
}

impl RoadDef {
    pub fn into_road(self) -> RoadSpline {
        RoadSpline {
            name: self.name,
            width_m: self.width_m,
            paved: self.paved,
            points: self
                .points
                .into_iter()
                .map(|p| DVec2::new(p[0], p[1]))
                .collect(),
        }
    }
}

impl SolidDef {
    pub fn into_solid(self) -> Result<Solid> {
        let rot = Quat::from_rotation_z(self.yaw_deg.to_radians())
            * Quat::from_rotation_y(self.pitch_deg.to_radians())
            * Quat::from_rotation_x(self.roll_deg.to_radians());
        Ok(Solid {
            pos: Vec3::from_array(self.pos),
            rot,
            half: Vec3::from_array(self.half),
            shape: parse_shape(&self.shape)?,
            material: parse_material(&self.material)?,
            tint: self.tint,
            min_lod: self.min_lod,
        })
    }
}

impl SpotDef {
    pub fn into_spot(self) -> Result<SpotOverride> {
        let ground = match self.ground {
            Some(ref g) => Some(parse_ground(g)?),
            None => None,
        };
        let solids = self
            .solids
            .into_iter()
            .map(SolidDef::into_solid)
            .collect::<Result<Vec<_>>>()
            .with_context(|| format!("invalid solid in spot '{}'", self.name))?;
        let flatten = self
            .flatten
            .into_iter()
            .map(FlattenDef::into_flatten)
            .collect::<Result<Vec<_>>>()
            .with_context(|| format!("invalid flatten entry in spot '{}'", self.name))?;
        let streams = (self.streams.into_iter())
            .map(|s| {
                if s.points.len() < 2 || s.points.iter().any(|p| p[3] <= 0.0) {
                    bail!(
                        "spot '{}': a stream needs two points with widths",
                        self.name
                    );
                }
                let points = s.points.into_iter().map(Vec4::from_array).collect();
                Ok(Stream { points })
            })
            .collect::<Result<Vec<_>>>()?;
        let effects = build_effects(self.effects)
            .with_context(|| format!("invalid effect in spot '{}'", self.name))?;
        Ok(SpotOverride {
            effects,
            name: self.name,
            center: DVec2::new(self.center[0], self.center[1]),
            radius_m: self.radius_m,
            flatten,
            ground,
            clear_flora: self.clear_flora,
            solids,
            streams,
            ships: self.ships.into_iter().map(ShipDef::into_ship).collect(),
            bridges: self.bridges.into_iter().map(StripDef::into_strip).collect(),
        })
    }
}

impl LandmarkDef {
    pub fn into_landmark(self) -> Result<MacroLandmark> {
        let solids = self
            .solids
            .into_iter()
            .map(SolidDef::into_solid)
            .collect::<Result<Vec<_>>>()
            .with_context(|| format!("invalid solid in landmark '{}'", self.name))?;
        Ok(MacroLandmark {
            name: self.name,
            pos: DVec3::new(self.pos[0], self.pos[1], self.pos[2]),
            solids,
        })
    }
}

pub fn parse_biome(s: &str) -> Result<Biome> {
    match s {
        "Ocean" => Ok(Biome::Ocean),
        "AlethiHeartland" => Ok(Biome::AlethiHeartland),
        "ShatteredPlains" => Ok(Biome::ShatteredPlains),
        "StormBarrens" => Ok(Biome::StormBarrens),
        "Frostlands" => Ok(Biome::Frostlands),
        "VedenHighlands" => Ok(Biome::VedenHighlands),
        "HorneaterPeaks" => Ok(Biome::HorneaterPeaks),
        "TowerMountains" => Ok(Biome::TowerMountains),
        "Purelake" => Ok(Biome::Purelake),
        "MakabakSteppe" => Ok(Biome::MakabakSteppe),
        "Shinovar" => Ok(Biome::Shinovar),
        "MistedMountains" => Ok(Biome::MistedMountains),
        "StormCoast" => Ok(Biome::StormCoast),
        "ReshiArchipelago" => Ok(Biome::ReshiArchipelago),
        "AimianRuins" => Ok(Biome::AimianRuins),
        "NightwatcherValley" => Ok(Biome::NightwatcherValley),
        _ => bail!("unknown Biome variant '{s}'"),
    }
}

pub fn parse_ground(s: &str) -> Result<Ground> {
    match s {
        "Ocean" => Ok(Ground::Ocean),
        "PurelakeWater" => Ok(Ground::PurelakeWater),
        "Cremstone" => Ok(Ground::Cremstone),
        "Shale" => Ok(Ground::Shale),
        "ChasmRock" => Ok(Ground::ChasmRock),
        "HighlandRock" => Ok(Ground::HighlandRock),
        "SteppeSoil" => Ok(Ground::SteppeSoil),
        "ShinGrass" => Ok(Ground::ShinGrass),
        "Farmland" => Ok(Ground::Farmland),
        "Snow" => Ok(Ground::Snow),
        "VolcanicRock" => Ok(Ground::VolcanicRock),
        "Sand" => Ok(Ground::Sand),
        "Cobble" => Ok(Ground::Cobble),
        "Road" => Ok(Ground::Road),
        "TroddenEarth" => Ok(Ground::TroddenEarth),
        "Foundation" => Ok(Ground::Foundation),
        _ => bail!("unknown Ground variant '{s}'"),
    }
}

pub fn parse_settlement_kind(s: &str) -> Result<SettlementKind> {
    match s {
        "ShepherdHut" => Ok(SettlementKind::ShepherdHut),
        "Hamlet" => Ok(SettlementKind::Hamlet),
        "Village" => Ok(SettlementKind::Village),
        "Town" => Ok(SettlementKind::Town),
        "City" => Ok(SettlementKind::City),
        "Capital" => Ok(SettlementKind::Capital),
        "Warcamp" => Ok(SettlementKind::Warcamp),
        "PurelakeStiltVillage" => Ok(SettlementKind::PurelakeStiltVillage),
        "Monastery" => Ok(SettlementKind::Monastery),
        "Urithiru" => Ok(SettlementKind::Urithiru),
        _ => bail!("unknown SettlementKind variant '{s}'"),
    }
}

pub fn parse_shape(s: &str) -> Result<Shape> {
    match s {
        "Box" => Ok(Shape::Box),
        "Cylinder" => Ok(Shape::Cylinder),
        "Rock" => Ok(Shape::Rock),
        "StormWedge" => Ok(Shape::StormWedge),
        "Dome" => Ok(Shape::Dome),
        "GableHouse" => Ok(Shape::GableHouse),
        "OathgateRing" => Ok(Shape::OathgateRing),
        "SteppedTier" => Ok(Shape::SteppedTier),
        "Fin" => Ok(Shape::Fin),
        "GableRoof" => Ok(Shape::GableRoof),
        "HipRoof" => Ok(Shape::HipRoof),
        "Battlement" => Ok(Shape::Battlement),
        "Hull" => Ok(Shape::Hull),
        "Sail" => Ok(Shape::Sail),
        "Arch" => Ok(Shape::Arch),
        "Quarter" => Ok(Shape::Quarter),
        "Pane" => Ok(Shape::Pane),
        "Overhang" => Ok(Shape::Overhang),
        "Blade0" => Ok(Shape::Blade0),
        "Blade1" => Ok(Shape::Blade1),
        "Blade2" => Ok(Shape::Blade2),
        "Blade3" => Ok(Shape::Blade3),
        "Vines" => Ok(Shape::Vines),
        "Fronds" => Ok(Shape::Fronds),
        "Coral" => Ok(Shape::Coral),
        "LeeRoof" => Ok(Shape::LeeRoof),
        "Balustrade" => Ok(Shape::Balustrade),
        "Bulb" => Ok(Shape::Bulb),
        "Cupola" => Ok(Shape::Cupola),
        _ => bail!("unknown Shape variant '{s}'"),
    }
}

pub fn parse_material(s: &str) -> Result<Material> {
    match s {
        "CremStone" => Ok(Material::CremStone),
        "DarkAshlar" => Ok(Material::DarkAshlar),
        "PaleLimestone" => Ok(Material::PaleLimestone),
        "Timber" => Ok(Material::Timber),
        "StormRoof" => Ok(Material::StormRoof),
        "Canvas" => Ok(Material::Canvas),
        "Bronze" => Ok(Material::Bronze),
        "FieldStone" => Ok(Material::FieldStone),
        "OchrePlaster" => Ok(Material::OchrePlaster),
        "StormlightGlass" => Ok(Material::StormlightGlass),
        "Facade" => Ok(Material::Facade),
        "Strata" => Ok(Material::Strata),
        "Glass" => Ok(Material::Glass),
        "Crop" => Ok(Material::Crop),
        "Cloister" => Ok(Material::Cloister),
        "Lattice" => Ok(Material::Lattice),
        "Prism" => Ok(Material::Prism),
        _ => bail!("unknown Material variant '{s}'"),
    }
}
