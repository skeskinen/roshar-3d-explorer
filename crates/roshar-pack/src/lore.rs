//! What there is to read about the world: places, events, people and groups, and how they relate.

use glam::DVec2;

/// A date of the Rosharan calendar: 10 months of 10 weeks of 5 days. Parts that are not known are 0,
/// so a date without a month sorts before the first month of its year.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct RosharDate {
    pub year: i32,
    pub month: u8,
    pub week: u8,
    pub day: u8,
}

impl RosharDate {
    /// Each part needs the one before it, and none may exceed the calendar.
    pub fn is_valid(&self) -> bool {
        self.month <= 10
            && self.week <= 10
            && self.day <= 5
            && (self.week == 0 || self.month > 0)
            && (self.day == 0 || self.week > 0)
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaceKind {
    Nation = 0,
    Region = 1,
    Mountains = 2,
    Sea = 3,
    Lake = 4,
    Islands = 5,
    Island = 6,
    City = 7,
    Town = 8,
    Site = 9,
    /// The far side of an Oathgate, in Shadesmar.
    Oathgate = 10,
}

impl PlaceKind {
    pub const ALL: [PlaceKind; 11] = [
        PlaceKind::Nation,
        PlaceKind::Region,
        PlaceKind::Mountains,
        PlaceKind::Sea,
        PlaceKind::Lake,
        PlaceKind::Islands,
        PlaceKind::Island,
        PlaceKind::City,
        PlaceKind::Town,
        PlaceKind::Site,
        PlaceKind::Oathgate,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }

    /// The name used in `world/lore/places.toml`.
    pub fn slug(self) -> &'static str {
        match self {
            PlaceKind::Nation => "nation",
            PlaceKind::Region => "region",
            PlaceKind::Mountains => "mountains",
            PlaceKind::Sea => "sea",
            PlaceKind::Lake => "lake",
            PlaceKind::Islands => "islands",
            PlaceKind::Island => "island",
            PlaceKind::City => "city",
            PlaceKind::Town => "town",
            PlaceKind::Site => "site",
            PlaceKind::Oathgate => "oathgate",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub kind: PlaceKind,
    pub shadesmar: bool,
    /// World metres. In Shadesmar, the point of the physical world it corresponds to.
    pub pos: DVec2,
    /// The line its name is written along on the map, world metres; empty if it has only a point.
    pub label: Vec<DVec2>,
    /// Index into `WorldPack::settlements` if this place is one of our towns.
    pub settlement: Option<u16>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub date: RosharDate,
    /// The date is a guess.
    pub circa: bool,
    /// Book and chapter, empty if no chapter tells it.
    pub chapter: String,
    /// Indices into `Lore::tags`.
    pub tags: Vec<u16>,
    pub shadesmar: bool,
    /// World metres as for places; `None` for what concerns the whole world.
    pub pos: Option<DVec2>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LoreKind {
    Place(Place),
    Event(Event),
    Character,
    /// A secret society.
    Group,
}

/// One thing that can be read about.
#[derive(Clone, Debug, PartialEq)]
pub struct LoreEntry {
    /// `places/kholinar`, `events/boots`, `characters/wit` or `groups/diagram`.
    pub id: String,
    pub name: String,
    pub text: String,
    /// Page of the Coppermind, empty if it has none.
    pub coppermind: String,
    pub kind: LoreKind,
    /// Indices of other entries, always in both directions.
    pub related: Vec<u16>,
}

impl LoreEntry {
    pub fn coppermind_url(&self) -> Option<String> {
        (!self.coppermind.is_empty())
            .then(|| format!("https://coppermind.net/wiki/{}", self.coppermind))
    }

    pub fn place(&self) -> Option<&Place> {
        match &self.kind {
            LoreKind::Place(p) => Some(p),
            _ => None,
        }
    }

    pub fn event(&self) -> Option<&Event> {
        match &self.kind {
            LoreKind::Event(e) => Some(e),
            _ => None,
        }
    }
}

/// What events can be filtered by: a book, or a story line.
#[derive(Clone, Debug, PartialEq)]
pub struct LoreTag {
    pub id: String,
    pub name: String,
    pub book: bool,
}

/// Areas that can be laid over the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layer {
    /// The ten Silver Kingdoms.
    Kingdoms = 0,
    /// Who holds what in the war of 1175.
    Control = 1,
    /// The nations of today.
    Nations = 2,
}

/// The sides of `Layer::Control` and their colours.
pub const SIDES: [(&str, [f32; 3]); 3] = [
    ("Coalition", [0.25, 0.60, 1.0]),
    ("Odium", [1.0, 0.28, 0.18]),
    ("Neutral", [1.0, 0.96, 0.82]),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub layer: Layer,
    pub name: String,
    /// The strongest channel is 1.
    pub color: [f32; 3],
    /// Corners in world metres. The coast cuts the area off.
    pub outline: Vec<DVec2>,
    /// The line its name is written along, empty if it isn't shown.
    pub label: Vec<DVec2>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lore {
    pub tags: Vec<LoreTag>,
    /// Places, then events in the order they happened, then characters and groups.
    pub entries: Vec<LoreEntry>,
    pub areas: Vec<Area>,
}

impl Lore {
    pub fn find(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }

    /// Like `find`, but the kind may be left out, as in `boots` for `events/boots`.
    pub fn find_short(&self, id: &str) -> Option<usize> {
        let same = |e: &LoreEntry| e.id.split_once('/').is_some_and(|(_, short)| short == id);
        (self.find(id)).or_else(|| self.entries.iter().position(same))
    }
}
