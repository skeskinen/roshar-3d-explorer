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
    /// Which of the cities in `BURNT` still stand, one bit for each. See `CityStyle::burnt`.
    pub unburnt: u8,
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

/// A city that burnt for good, and the event after which it lies in ruins.
struct Burnt {
    settlement: &'static str,
    event: &'static str,
    area: SceneArea,
}

const BURNT: [Burnt; 2] = [
    Burnt {
        settlement: "Rathalas (The Rift)",
        event: "events/return-to-the-rift",
        area: RIFT_AREA,
    },
    Burnt {
        settlement: "Vedenar",
        event: "events/taravangian-crowned-king-of-jah-keved",
        area: SceneArea {
            center: DVec2::new(3_303_600.0, 1_096_480.0),
            radius_m: 1_500.0,
        },
    },
];

impl Era {
    pub const ALL_UNBURNT: u8 = (1 << BURNT.len()) - 1;

    /// Whether the fire that ruined this city is still to come.
    pub fn stands(self, settlement: &str) -> bool {
        (BURNT.iter().enumerate())
            .any(|(i, b)| b.settlement == settlement && self.unburnt >> i & 1 == 1)
    }

    /// Where the world looks different.
    pub fn changes(self, other: Self) -> Vec<SceneArea> {
        let tower = (self.tower != other.tower).then_some(TOWER_AREA);
        let differ = self.unburnt ^ other.unburnt;
        let cities = (BURNT.iter().enumerate())
            .filter(|(i, _)| differ >> i & 1 == 1)
            .map(|(_, b)| b.area);
        tower.into_iter().chain(cities).collect()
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
            unburnt: (BURNT.iter().enumerate())
                .filter(|(_, b)| !begun(b.event))
                .fold(0, |bits, (i, _)| bits | 1 << i),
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
                unburnt: match scene.unburnt {
                    true => Era::ALL_UNBURNT,
                    false => self.era.unburnt,
                },
            },
            None => self.era,
        }
    }
}
