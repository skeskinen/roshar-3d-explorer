//! Places that changed for good at a date, and how they are at another.

use glam::DVec2;

use serde::{Deserialize, Serialize};

use crate::{RosharDate, SceneArea, WorldPack};

/// How Urithiru is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Tower {
    /// With its lights, warmth and fields, as the Radiants built it and as it is in the end.
    #[default]
    Awake = 0,
    /// Left to itself, dark and empty.
    Dormant = 1,
    /// Lived in, by the light that people have brought.
    Settled = 2,
    /// Taken by the Fused.
    Held = 3,
    /// At the moment it wakes.
    Waking = 4,
}

impl Tower {
    pub fn from_u8(v: u8) -> Option<Self> {
        [
            Self::Awake,
            Self::Dormant,
            Self::Settled,
            Self::Held,
            Self::Waking,
        ]
        .get(v as usize)
        .copied()
    }
}

/// What is different between dates. The default is the world after everything that has been told.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Era {
    pub tower: Tower,
    /// Cities that burnt for good still stand, see `CityStyle::burnt`.
    pub unburnt: bool,
}

/// All of Urithiru, and all of Rathalas.
pub const TOWER_AREA: SceneArea = SceneArea {
    center: DVec2::new(2_420_736.0, 1_257_472.0),
    radius_m: 1_700.0,
};
pub const RIFT_AREA: SceneArea = SceneArea {
    center: DVec2::new(4_126_100.0, 1_270_300.0),
    radius_m: 1_700.0,
};

impl Era {
    /// Where the world looks different.
    pub fn changes(self, other: Self) -> Vec<SceneArea> {
        let tower = (self.tower != other.tower).then_some(TOWER_AREA);
        let rift = (self.unburnt != other.unburnt).then_some(RIFT_AREA);
        tower.into_iter().chain(rift).collect()
    }
}

impl WorldPack {
    /// How things were on a date. Each change comes with its event.
    pub fn era_of(&self, date: RosharDate) -> Era {
        let since = |id: &str| {
            let entry = self.lore.find(id).map(|i| &self.lore.entries[i]);
            entry.and_then(|e| e.event()).map(|e| date >= e.date)
        };
        let begun = |id: &str| since(id).unwrap_or(true);
        let tower = if begun("events/urithiru-liberated") || !begun("events/the-recreance") {
            Tower::Awake
        } else if begun("events/urithiru-captured") {
            Tower::Held
        } else if begun("events/urithiru-rediscovered") {
            Tower::Settled
        } else {
            Tower::Dormant
        };
        Era {
            tower,
            unburnt: !begun("events/return-to-the-rift"),
        }
    }

    /// The same world as it was in another era.
    pub fn with_era(&self, era: Era) -> Self {
        Self {
            era,
            ..self.clone()
        }
    }

    /// The era of the world, with what the active scene says about it.
    pub fn era_shown(&self) -> Era {
        match self.active_scene() {
            Some(scene) => Era {
                tower: scene.tower.unwrap_or(self.era.tower),
                unburnt: scene.unburnt || self.era.unburnt,
            },
            None => self.era,
        }
    }
}
