//! Scenes: a place as it was during an event.

use glam::{DVec2, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{FlattenShape, Ground, SpotOverride, Tower};

/// Changes to the area around one event, `world/scenes/<event>.toml`. Only seen while the scene is
/// the active one of its world, see `WorldPack::with_scene`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    /// Id of the event in the lore, `events/...`.
    pub event: String,
    /// Centre, radius, new objects and levelled ground. Nothing beyond the radius changes.
    pub place: SpotOverride,
    pub hide: Vec<Hide>,
    pub paint: Vec<Paint>,
    pub ruin: Vec<Ruin>,
    /// Before the fire that a city never recovered from, see `CityStyle::burnt`.
    pub unburnt: bool,
    /// How Urithiru is, if the event changes it.
    pub tower: Option<Tower>,
    pub light: SceneLight,
    /// Where one arrives, relative to the centre, with heights above the ground there.
    pub eye: Vec3,
    pub target: Vec3,
    /// Vertical field of view in degrees.
    pub fov: f32,
    pub people: Vec<Group>,
}

/// People who are there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub area: Patch,
    /// As many as find room in the area, at most.
    pub count: u16,
    pub doing: Doing,
    /// Soldiers with spears, or people of any kind.
    pub soldiers: bool,
    /// Direction that they look in, radians.
    pub facing: f32,
    /// Of the soldiers' coats, if not that of their land, and of those they fight.
    pub tint: Option<Vec3>,
    pub against: Option<Vec3>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Doing {
    /// Here and there, some of them talking.
    Stand = 0,
    /// In line, all looking the same way.
    Ranks = 1,
    /// Man against man, half of them on either side.
    Fight = 2,
}

impl Doing {
    pub fn from_u8(v: u8) -> Option<Self> {
        [Self::Stand, Self::Ranks, Self::Fight]
            .get(v as usize)
            .copied()
    }
}

/// Part of a scene's area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub shape: FlattenShape,
    /// Relative to the centre of the scene.
    pub center: Vec2,
}

impl Patch {
    /// Signed distance from the edge, negative inside.
    pub fn distance(&self, p: Vec2) -> f32 {
        self.shape.distance(p - self.center)
    }

    /// How far it reaches from the centre of the scene.
    pub fn reach_m(&self) -> f32 {
        self.center.length() + self.shape.reach_m()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Hidden {
    All = 0,
    Solids = 1,
    Plants = 2,
}

impl Hidden {
    pub fn from_u8(v: u8) -> Option<Self> {
        [Self::All, Self::Solids, Self::Plants]
            .get(v as usize)
            .copied()
    }
}

/// Objects of the ordinary world that are gone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hide {
    pub area: Patch,
    pub what: Hidden,
}

/// Town houses that have burnt out, roofless and with broken walls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ruin {
    pub area: Patch,
    /// Of the houses there, 0 to 1.
    pub share: f32,
}

/// Other ground, with a frayed edge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    pub area: Patch,
    pub ground: Ground,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum SceneSky {
    #[default]
    Clear = 0,
    Highstorm = 1,
    HighstormImpact = 2,
    Everstorm = 3,
    /// Both, one from either side.
    Clash = 4,
    /// Clear, with the moons up.
    Night = 5,
}

impl SceneSky {
    pub fn from_u8(v: u8) -> Option<Self> {
        [
            Self::Clear,
            Self::Highstorm,
            Self::HighstormImpact,
            Self::Everstorm,
            Self::Clash,
            Self::Night,
        ]
        .get(v as usize)
        .copied()
    }
}

/// Weather and light: one of the ordinary skies, with what differs from it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneLight {
    pub sky: SceneSky,
    /// Direction to the sun.
    pub sun: Option<Vec3>,
    pub sun_light: Option<Vec3>,
    pub sky_light: Option<Vec3>,
    pub haze: Option<Vec3>,
    pub haze_per_metre: Option<f32>,
    /// Share of the sky that a layer of cloud in the colour of the haze covers.
    pub clouds: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneArea {
    pub center: DVec2,
    pub radius_m: f64,
}

impl SceneArea {
    pub fn holds(&self, xy: DVec2) -> bool {
        self.center.distance(xy) <= self.radius_m
    }

    /// Whether the rectangle from `min` to `max` has a part in it.
    pub fn touches(&self, min: DVec2, max: DVec2) -> bool {
        self.center.distance(self.center.clamp(min, max)) <= self.radius_m
    }
}

impl Scene {
    pub fn center(&self) -> DVec2 {
        self.place.center
    }

    /// The circle in which something may change.
    pub fn area(&self) -> SceneArea {
        SceneArea {
            center: self.center(),
            radius_m: self.place.radius_m as f64,
        }
    }

    /// Share of the houses at a place that have burnt out.
    pub fn ruined(&self, xy: DVec2) -> f32 {
        let p = (xy - self.center()).as_vec2();
        (self.ruin.iter())
            .filter(|r| r.area.distance(p) <= 0.0)
            .map(|r| r.share)
            .fold(0.0, f32::max)
    }

    pub fn hides(&self, xy: DVec2, plant: bool) -> bool {
        let p = (xy - self.center()).as_vec2();
        self.hide.iter().any(|h| {
            let kind = match h.what {
                Hidden::All => true,
                Hidden::Solids => !plant,
                Hidden::Plants => plant,
            };
            kind && h.area.distance(p) <= 0.0
        })
    }
}
