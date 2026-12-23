//! Which of the two worlds the explorer is in: the physical one, or Shadesmar below it.

use glam::{DVec2, DVec3};
use roshar_gen::shadesmar;
use roshar_pack::{Ground, LoreEntry, PlaceKind, WorldPack};

use crate::hud::{current_nation_biome, heading_and_distance, nearest_settlement_info};

/// Seconds from one world to the other.
const SECONDS: f64 = 2.8;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Realm {
    /// Where the way leads.
    pub shadesmar: bool,
    /// How far it has gone: 0 in the physical world, 1 in Shadesmar.
    pub share: f32,
}

impl Realm {
    /// All the way there.
    pub fn of(shadesmar: bool) -> Self {
        Self {
            shadesmar,
            share: f32::from(shadesmar),
        }
    }

    /// Whether most of what is to be seen is Shadesmar.
    pub fn is_there(self) -> bool {
        self.share >= 0.5
    }

    pub(crate) fn is_changing(self) -> bool {
        self != Self::of(self.shadesmar)
    }

    pub(crate) fn advance(&mut self, dt: f64) {
        let step = (dt / SECONDS) as f32;
        let goal = f32::from(self.shadesmar);
        self.share += (goal - self.share).clamp(-step, step);
    }

    /// Height of the ground or the water, obsidian or beads.
    pub fn ground(self, world: &WorldPack, xy: DVec2) -> f64 {
        shadesmar::ground_between(world, xy, self.share)
    }

    /// `xy` at height `z`, or higher if the ground is not `clearance` below that.
    pub(crate) fn above(self, world: &WorldPack, xy: DVec2, z: f64, clearance: f64) -> DVec3 {
        xy.extend(z.max(self.ground(world, xy) + clearance))
    }
}

/// Whether an entry is about something in Shadesmar.
pub fn is_in_shadesmar(entry: &LoreEntry) -> bool {
    entry.place().is_some_and(|p| p.shadesmar) || entry.event().is_some_and(|e| e.shadesmar)
}

/// Where a point is: the land, and what is there.
pub fn location(world: &WorldPack, xy: DVec2, shadesmar: bool) -> (String, String) {
    if !shadesmar {
        let (nation, biome) = current_nation_biome(world, xy);
        return (nation, biome.to_string());
    }
    let (ground, ..) = world.sample_macro_cell(xy);
    let beads = !matches!(ground, Ground::Ocean | Ground::PurelakeWater);
    // Lands are named on the obsidian, seas on the beads.
    let kind = if beads {
        PlaceKind::Sea
    } else {
        PlaceKind::Region
    };
    let places = (world.lore.entries.iter())
        .filter_map(|e| Some((e, e.place().filter(|p| p.shadesmar && p.kind == kind)?)));
    let distance = |label: &[DVec2]| {
        let near = label.iter().map(|p| p.distance_squared(xy));
        near.fold(f64::INFINITY, f64::min)
    };
    let nearest = places.min_by(|a, b| distance(&a.1.label).total_cmp(&distance(&b.1.label)));
    let name = nearest.map_or("Shadesmar".into(), |(e, _)| e.name.clone());
    let ground = if beads { "Beads" } else { "Obsidian" };
    (name, ground.into())
}

/// Name, distance and direction of the town, or place of Shadesmar, that is nearest to a point.
pub fn nearest_place(
    world: &WorldPack,
    xy: DVec2,
    shadesmar: bool,
) -> Option<(String, f64, &'static str)> {
    if !shadesmar {
        return nearest_settlement_info(world, xy);
    }
    let marks = marks(world).map(|(e, pos)| (e, pos - xy));
    let (entry, way) = marks.min_by(|a, b| a.1.length().total_cmp(&b.1.length()))?;
    let (heading, distance) = heading_and_distance(way);
    Some((entry.name.clone(), distance, heading))
}

/// Everything in Shadesmar that is at one point.
pub(crate) fn marks(world: &WorldPack) -> impl Iterator<Item = (&LoreEntry, DVec2)> {
    let at_point = |k: PlaceKind| {
        matches!(
            k,
            PlaceKind::City | PlaceKind::Town | PlaceKind::Site | PlaceKind::Oathgate
        )
    };
    (world.lore.entries.iter()).filter_map(move |e| {
        let place = e.place().filter(|p| p.shadesmar && at_point(p.kind))?;
        Some((e, place.pos))
    })
}
