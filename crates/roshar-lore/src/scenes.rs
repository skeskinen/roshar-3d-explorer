//! Loader of `world/scenes/<event>.toml`: places as they were during an event.

use std::{fs, path::Path};

use anyhow::{Context, Result, bail, ensure};
use glam::{DVec2, Vec2, Vec3};
use roshar_pack::{
    Doing, Group, Hidden, Hide, Lore, Paint, Patch, Ruin, Scene, SceneLight, SceneSky, Solid,
    SpotOverride, Tower,
};
use serde::Deserialize;

use crate::{
    props::{BarricadeDef, CampDef, LadderDef, LitterDef, RubbleDef, fires_in},
    schema::{
        EffectDef, FlattenDef, ShipDef, SolidDef, StripDef, build_effects, parse_ground, shape,
    },
    sorted_toml_files,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneFile {
    /// World position of the centre; everything else is relative to it, `x` east and `y` north.
    center: [f64; 2],
    /// Nothing beyond this distance changes.
    radius_m: f32,
    camera: CameraDef,
    #[serde(default)]
    light: LightDef,
    #[serde(default)]
    hide: Vec<HideDef>,
    #[serde(default)]
    paint: Vec<PaintDef>,
    #[serde(default)]
    ruin: Vec<RuinDef>,
    /// The city stands as it did before the fire that ruined it for good (`burnt` in its style).
    #[serde(default)]
    unburnt: bool,
    /// Urithiru `awake`, `dormant`, `settled`, `held` or `waking`.
    tower: Option<String>,
    #[serde(default)]
    flatten: Vec<FlattenDef>,
    #[serde(default)]
    solids: Vec<SolidDef>,
    #[serde(default)]
    effects: Vec<EffectDef>,
    #[serde(default)]
    ships: Vec<ShipDef>,
    /// Portable ones, from rim to rim.
    #[serde(default)]
    bridges: Vec<StripDef>,
    #[serde(default)]
    litter: Vec<LitterDef>,
    #[serde(default)]
    camps: Vec<CampDef>,
    #[serde(default)]
    rubble: Vec<RubbleDef>,
    #[serde(default)]
    barricades: Vec<BarricadeDef>,
    #[serde(default)]
    ladders: Vec<LadderDef>,
    #[serde(default)]
    people: Vec<GroupDef>,
}

/// Where one arrives. Heights are above the ground at that point.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CameraDef {
    eye: Vec3,
    target: Vec3,
    #[serde(default = "default_fov")]
    fov: f32,
}

fn default_fov() -> f32 {
    55.0
}

/// `sky` is `clear`, `highstorm`, `highstorm_impact`, `everstorm`, `clash` (both storms) or
/// `night`; the rest replaces parts of it.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LightDef {
    sky: Option<String>,
    /// Direction to the sun: degrees clockwise from north, and above the horizon.
    sun_deg: Option<[f32; 2]>,
    sun_light: Option<Vec3>,
    sky_light: Option<Vec3>,
    haze: Option<Vec3>,
    /// Share of the light that the haze takes in a kilometre, roughly.
    haze_per_km: Option<f32>,
    /// Share of the sky behind clouds in the colour of the haze.
    #[serde(default)]
    clouds: f32,
}

/// Outline of an area, as for `[[spots.flatten]]`.
#[derive(Debug, Deserialize)]
pub(crate) struct AreaDef {
    shape: String,
    #[serde(default)]
    center: [f32; 2],
    radius_m: Option<f32>,
    half: Option<[f32; 2]>,
    #[serde(default)]
    yaw_deg: f32,
    points: Option<Vec<[f32; 2]>>,
}

#[derive(Debug, Deserialize)]
struct HideDef {
    #[serde(flatten)]
    area: AreaDef,
    /// `all`, `solids` or `plants`.
    what: String,
}

/// Town houses of a planned city (`world/cities`) that have burnt out.
#[derive(Debug, Deserialize)]
struct RuinDef {
    #[serde(flatten)]
    area: AreaDef,
    /// Of the houses there, 0 to 1.
    share: f32,
    /// How many large fires still burn there.
    #[serde(default)]
    fires: usize,
}

#[derive(Debug, Deserialize)]
struct PaintDef {
    #[serde(flatten)]
    area: AreaDef,
    ground: String,
}

/// People of no name.
#[derive(Debug, Deserialize)]
struct GroupDef {
    #[serde(flatten)]
    area: AreaDef,
    count: u16,
    /// `stand` about, stand in `ranks` or `fight`.
    doing: String,
    /// With spears, all in the same coat.
    #[serde(default)]
    soldiers: bool,
    /// Degrees anticlockwise from east.
    #[serde(default)]
    facing_deg: f32,
    tint: Option<Vec3>,
    /// Coats of those they fight.
    against: Option<Vec3>,
}

impl GroupDef {
    fn into_group(self) -> Result<Group> {
        Ok(Group {
            area: self.area.into_patch()?,
            count: self.count,
            doing: match self.doing.as_str() {
                "stand" => Doing::Stand,
                "ranks" => Doing::Ranks,
                "fight" => Doing::Fight,
                other => bail!("people cannot '{other}'"),
            },
            soldiers: self.soldiers,
            facing: self.facing_deg.to_radians(),
            tint: self.tint,
            against: self.against,
        })
    }
}

impl AreaDef {
    pub fn into_patch(self) -> Result<Patch> {
        Ok(Patch {
            shape: shape(
                &self.shape,
                self.radius_m,
                self.half,
                self.yaw_deg,
                self.points,
            )?,
            center: Vec2::from_array(self.center),
        })
    }
}

impl LightDef {
    fn into_light(self) -> Result<SceneLight> {
        Ok(SceneLight {
            sky: match self.sky.as_deref() {
                None | Some("clear") => SceneSky::Clear,
                Some("highstorm") => SceneSky::Highstorm,
                Some("highstorm_impact") => SceneSky::HighstormImpact,
                Some("everstorm") => SceneSky::Everstorm,
                Some("clash") => SceneSky::Clash,
                Some("night") => SceneSky::Night,
                Some(other) => bail!("unknown sky '{other}'"),
            },
            sun: self.sun_deg.map(|[from_north, up]| {
                let (s, c) = from_north.to_radians().sin_cos();
                let (z, flat) = up.to_radians().sin_cos();
                Vec3::new(s * flat, c * flat, z)
            }),
            sun_light: self.sun_light,
            sky_light: self.sky_light,
            haze: self.haze,
            haze_per_metre: self.haze_per_km.map(|h| h / 1000.0),
            clouds: self.clouds.clamp(0.0, 1.0),
        })
    }
}

impl SceneFile {
    fn into_scene(self, event: String) -> Result<Scene> {
        let hide = (self.hide.into_iter())
            .map(|h| {
                Ok(Hide {
                    what: match h.what.as_str() {
                        "all" => Hidden::All,
                        "solids" => Hidden::Solids,
                        "plants" => Hidden::Plants,
                        other => bail!("cannot hide '{other}'"),
                    },
                    area: h.area.into_patch()?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let paint = (self.paint.into_iter())
            .map(|p| {
                Ok(Paint {
                    ground: parse_ground(&p.ground)?,
                    area: p.area.into_patch()?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut burning = Vec::new();
        let ruin = (self.ruin.into_iter())
            .map(|r| {
                let area = r.area.into_patch()?;
                fires_in(&area, r.fires, &mut burning);
                Ok(Ruin {
                    share: r.share,
                    area,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let people = (self.people.into_iter())
            .map(GroupDef::into_group)
            .collect::<Result<Vec<_>>>()?;
        let flatten = (self.flatten.into_iter())
            .map(FlattenDef::into_flatten)
            .collect::<Result<Vec<_>>>()?;
        let mut solids = (self.solids.into_iter())
            .map(SolidDef::into_solid)
            .collect::<Result<Vec<_>>>()?;

        let mut effects = build_effects(self.effects)?;
        effects.append(&mut burning);
        (self.litter.into_iter()).try_for_each(|l| l.build(&mut solids))?;
        (self.camps.into_iter()).try_for_each(|c| c.build(&mut solids, &mut effects))?;
        (self.rubble.into_iter()).try_for_each(|r| r.build(&mut solids))?;
        (self.barricades.into_iter()).try_for_each(|b| b.build(&mut solids))?;
        (self.ladders.into_iter()).try_for_each(|l| l.build(&mut solids))?;

        let reach = |s: &Solid| s.pos.truncate().length() + s.half.length();
        let ships: Vec<_> = self.ships.into_iter().map(ShipDef::into_ship).collect();
        let reaches = (hide.iter().map(|h| h.area.reach_m()))
            .chain(paint.iter().map(|p| p.area.reach_m()))
            .chain(ruin.iter().map(|r| r.area.reach_m()))
            .chain(people.iter().map(|g| g.area.reach_m()))
            .chain(flatten.iter().map(|f| f.center.length() + f.reach_m()))
            .chain(solids.iter().map(reach))
            .chain((effects.iter()).map(|e| e.pos.truncate().length() + e.radius_m))
            .chain((ships.iter()).map(|s| s.pos.length() + s.length_m));
        let far = reaches.fold(0.0, f32::max);
        ensure!(
            far <= self.radius_m,
            "something reaches {far:.0} m from the centre, but radius_m is {}",
            self.radius_m
        );
        Ok(Scene {
            place: SpotOverride {
                name: event.clone(),
                center: DVec2::from_array(self.center),
                radius_m: self.radius_m,
                flatten,
                ground: None,
                clear_flora: false,
                solids,
                streams: Vec::new(),
                effects,
                ships,
                bridges: self.bridges.into_iter().map(StripDef::into_strip).collect(),
            },
            event,
            hide,
            paint,
            ruin,
            unburnt: self.unburnt,
            tower: match self.tower.as_deref() {
                None => None,
                Some("awake") => Some(Tower::Awake),
                Some("dormant") => Some(Tower::Dormant),
                Some("settled") => Some(Tower::Settled),
                Some("held") => Some(Tower::Held),
                Some("waking") => Some(Tower::Waking),
                Some(other) => bail!("the tower cannot be '{other}'"),
            },
            light: self.light.into_light()?,
            eye: self.camera.eye,
            target: self.camera.target,
            fov: self.camera.fov,
            people,
        })
    }
}

pub fn load_scenes(dir: &Path, lore: &Lore) -> Result<Vec<Scene>> {
    let mut scenes = Vec::new();
    if !dir.exists() {
        return Ok(scenes);
    }
    for path in sorted_toml_files(dir)? {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let load = || {
            let event = format!("events/{name}");
            let found = lore.find(&event).and_then(|i| lore.entries[i].event());
            let Some(at) = found.and_then(|e| e.pos) else {
                bail!("there is no event '{event}' with a position");
            };
            let text = fs::read_to_string(&path)?;
            let scene = toml::from_str::<SceneFile>(&text)?.into_scene(event)?;
            let away = scene.center().distance(at);
            // The positions of events are read from a map of the whole continent.
            ensure!(away < 200_000.0, "it is {away:.0} m from its event");
            Ok(scene)
        };
        scenes.push(load().with_context(|| format!("failed to load {}", path.display()))?);
    }
    Ok(scenes)
}
