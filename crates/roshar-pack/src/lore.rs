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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lore {
    pub tags: Vec<LoreTag>,
    /// Places, then events in the order they happened, then characters and groups.
    pub entries: Vec<LoreEntry>,
}

impl Lore {
    pub fn find(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }
}
