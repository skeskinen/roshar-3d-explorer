//! Loader for `world/lore/`: places, events, people and groups, with every reference checked.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use glam::DVec2;
use roshar_pack::{
    Area, Event, Layer, Lore, LoreEntry, LoreKind, LoreTag, Place, PlaceKind, RosharDate, SIDES,
    Settlement,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

/// Size of the 17th Shard's map, which `map` positions refer to; y goes down.
pub const MAP_SIZE: DVec2 = DVec2::new(1024.0, 512.0);

/// Within this many map units (about 10 km) of a town, an event is taken to be in it.
const IN_TOWN: f64 = 1.5;
/// How far a town pulls the events around it along when it is not where their map has it.
const TOWN_PULL: f64 = 6.0;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct LoreFile {
    tags: Vec<TagDef>,
    places: Vec<PlaceDef>,
    events: Vec<EventDef>,
    characters: Vec<EntryDef>,
    groups: Vec<EntryDef>,
    kingdoms: Vec<AreaDef>,
    control: Vec<AreaDef>,
    nations: Vec<AreaDef>,
    warp: Option<Warp>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TagDef {
    id: String,
    name: String,
    #[serde(default)]
    book: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryDef {
    id: String,
    name: String,
    text: String,
    #[serde(default)]
    coppermind: String,
    #[serde(default)]
    related: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaceDef {
    id: String,
    name: String,
    text: String,
    #[serde(default)]
    coppermind: String,
    #[serde(default)]
    related: Vec<String>,
    kind: String,
    #[serde(default)]
    shadesmar: bool,
    map: Option<DVec2>,
    settlement: Option<String>,
    #[serde(default)]
    label: Vec<DVec2>,
    /// World metres, where neither the map nor a town says it well.
    pos: Option<DVec2>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EventDef {
    id: String,
    name: String,
    text: String,
    #[serde(default)]
    coppermind: String,
    #[serde(default)]
    related: Vec<String>,
    date: Vec<i32>,
    #[serde(default)]
    circa: bool,
    #[serde(default)]
    chapter: String,
    tags: Vec<String>,
    #[serde(default)]
    shadesmar: bool,
    map: Option<DVec2>,
    settlement: Option<String>,
}

/// An area of a map layer; `area` and `label` are positions on their map.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AreaDef {
    name: String,
    color: Option<[f32; 3]>,
    side: Option<String>,
    area: Vec<DVec2>,
    #[serde(default)]
    label: Vec<DVec2>,
}

/// Where points of their map lie in our world: a grid fitted by `tools/fit-map`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Warp {
    /// Map units between grid points.
    step: f64,
    /// Rows from north to south.
    world_km: Vec<Vec<DVec2>>,
}

impl Warp {
    /// World metres of a point of the map, by bilinear interpolation.
    fn at(&self, id: &str, map: DVec2) -> Result<DVec2> {
        ensure!(
            map.cmpge(DVec2::ZERO).all() && map.cmple(MAP_SIZE).all(),
            "'{id}' is outside the map at {map}"
        );
        let u = map / self.step;
        let (x, y) = (u.x as usize, u.y as usize);
        let t = u - DVec2::new(x as f64, y as f64);
        let at = |x: usize, y: usize| {
            let row = &self.world_km[y.min(self.world_km.len() - 1)];
            row[x.min(row.len() - 1)]
        };
        let north = at(x, y).lerp(at(x + 1, y), t.x);
        let south = at(x, y + 1).lerp(at(x + 1, y + 1), t.x);
        Ok(north.lerp(south, t.y) * 1000.0)
    }
}

/// A town on both maps.
struct Shared {
    map: DVec2,
    pos: DVec2,
    /// From where the warp puts it to where it is.
    offset: DVec2,
}

/// Where an event is that their map has at `map` and the warp at `pos`. Our towns are up to 300 km from
/// where their map has them, and what happens in or near a town has to come along.
fn beside_towns(towns: &[Shared], map: DVec2, pos: DVec2) -> DVec2 {
    let far = |t: &&Shared| t.map.distance_squared(map);
    if let Some(t) = towns.iter().min_by(|a, b| far(a).total_cmp(&far(b)))
        && t.map.distance(map) < IN_TOWN
    {
        return t.pos;
    }
    // The small constant is the weight of staying put.
    let (mut sum, mut weight) = (DVec2::ZERO, 0.05);
    for t in towns {
        let w = (-far(&t) / (TOWN_PULL * TOWN_PULL)).exp();
        sum += t.offset * w;
        weight += w;
    }
    pos + sum / weight
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let text =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("failed to parse {}", path.display()))
}

/// Load `world/lore/`. A relation given on one side is added on the other.
pub fn load_lore(dir: &Path, settlements: &[Settlement]) -> Result<Lore> {
    let mut all = LoreFile::default();
    for path in crate::sorted_toml_files(dir)? {
        let file: LoreFile = read(&path)?;
        all.tags.extend(file.tags);
        all.places.extend(file.places);
        all.events.extend(file.events);
        all.characters.extend(file.characters);
        all.groups.extend(file.groups);
        all.kingdoms.extend(file.kingdoms);
        all.nations.extend(file.nations);
        all.control.extend(file.control);
        all.warp = all.warp.or(file.warp);
    }
    build(all, settlements)
}

fn build(all: LoreFile, settlements: &[Settlement]) -> Result<Lore> {
    let tags: Vec<LoreTag> = (all.tags.into_iter())
        .map(|TagDef { id, name, book }| LoreTag { id, name, book })
        .collect();
    let mut tag_index = HashMap::new();
    for (i, t) in tags.iter().enumerate() {
        let old = tag_index.insert(t.id.clone(), i as u16);
        ensure!(old.is_none(), "tag '{}' is defined twice", t.id);
    }

    let warp = all.warp.context("no [warp] in world/lore")?;
    let rows = &warp.world_km;
    ensure!(
        warp.step > 0.0 && !rows.is_empty() && rows.iter().all(|r| !r.is_empty()),
        "the [warp] is empty"
    );
    let town = |id: &str, name: &Option<String>| {
        let find = |n: &String| {
            (settlements.iter().position(|s| s.name == *n))
                .with_context(|| format!("'{id}' names no town: '{n}'"))
        };
        name.as_ref().map(find).transpose()
    };
    let mut shared = Vec::new();
    for p in &all.places {
        if let (Some(map), Some(i)) = (p.map, town(&p.id, &p.settlement)?) {
            let pos = settlements[i].pos;
            let offset = pos - warp.at(&p.id, map)?;
            shared.push(Shared { map, pos, offset });
        }
    }

    let mut entries = Vec::new();
    let mut links = Vec::new();
    let mut add = |folder: &str, def: EntryDef, kind: LoreKind| {
        links.push(def.related);
        entries.push(LoreEntry {
            id: format!("{folder}/{}", def.id),
            name: def.name,
            text: def.text,
            coppermind: def.coppermind,
            kind,
            related: Vec::new(),
        });
    };
    for p in all.places {
        let kind = (PlaceKind::ALL.into_iter())
            .find(|k| k.slug() == p.kind)
            .with_context(|| format!("place '{}' has the unknown kind '{}'", p.id, p.kind))?;
        let settlement = town(&p.id, &p.settlement)?;
        let pos = match (p.pos, settlement, p.map) {
            (Some(pos), ..) => pos,
            (_, Some(i), _) => settlements[i].pos,
            (_, _, Some(map)) if matches!(kind, PlaceKind::Oathgate | PlaceKind::Site) => {
                beside_towns(&shared, map, warp.at(&p.id, map)?)
            }
            (_, _, Some(map)) => warp.at(&p.id, map)?,
            _ => bail!("nothing says where '{}' is", p.id),
        };
        // A place that is not where their map has it takes its name along.
        let shift = match p.map {
            Some(map) => pos - warp.at(&p.id, map)?,
            None => DVec2::ZERO,
        };
        let label = (p.label.iter())
            .map(|&v| Ok(warp.at(&p.id, v)? + shift))
            .collect::<Result<_>>()?;
        let place = Place {
            kind,
            label,
            shadesmar: p.shadesmar,
            pos,
            settlement: settlement.map(|i| i as u16),
        };
        let def = EntryDef {
            id: p.id,
            name: p.name,
            text: p.text,
            coppermind: p.coppermind,
            related: p.related,
        };
        add("places", def, LoreKind::Place(place));
    }
    let mut events = Vec::new();
    for e in all.events {
        let tags = (e.tags.iter())
            .map(|t| {
                let known = tag_index.get(t).copied();
                known.with_context(|| format!("event '{}' has the unknown tag '{t}'", e.id))
            })
            .collect::<Result<_>>()?;
        let pos = match (town(&e.id, &e.settlement)?, e.map) {
            (Some(i), _) => Some(settlements[i].pos),
            (_, Some(map)) => Some(beside_towns(&shared, map, warp.at(&e.id, map)?)),
            _ => None,
        };
        let event = Event {
            date: date(&e.date).with_context(|| format!("event '{}'", e.id))?,
            circa: e.circa,
            chapter: e.chapter,
            tags,
            shadesmar: e.shadesmar,
            pos,
        };
        let def = EntryDef {
            id: e.id,
            name: e.name,
            text: e.text,
            coppermind: e.coppermind,
            related: e.related,
        };
        events.push((def, event));
    }
    // Stable: what happened on the same day stays in the order of the file.
    events.sort_by_key(|(_, e)| e.date);
    for (def, event) in events {
        add("events", def, LoreKind::Event(event));
    }
    for c in all.characters {
        add("characters", c, LoreKind::Character);
    }
    for g in all.groups {
        add("groups", g, LoreKind::Group);
    }

    let mut index = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        ensure!(!e.name.is_empty(), "'{}' has no name", e.id);
        ensure!(!e.text.is_empty(), "'{}' has no text", e.id);
        ensure!(
            !e.coppermind.contains(char::is_whitespace),
            "'{}' links to '{}', which is no page address",
            e.id,
            e.coppermind
        );
        let old = index.insert(e.id.clone(), i);
        ensure!(old.is_none(), "'{}' is defined twice", e.id);
    }
    // Own relations first, in the order written, then those that others claim.
    let mut related: Vec<Vec<u16>> = Vec::new();
    for (i, names) in links.iter().enumerate() {
        let mut own = Vec::new();
        for name in names {
            let Some(&to) = index.get(name) else {
                bail!(
                    "'{}' is related to '{name}', which is missing",
                    entries[i].id
                );
            };
            ensure!(to != i, "'{name}' is related to itself");
            if !own.contains(&(to as u16)) {
                own.push(to as u16);
            }
        }
        related.push(own);
    }
    for (from, own) in related.clone().into_iter().enumerate() {
        for to in own {
            let back = &mut related[to as usize];
            if !back.contains(&(from as u16)) {
                back.push(from as u16);
            }
        }
    }
    for (e, r) in entries.iter_mut().zip(related) {
        e.related = r;
    }
    let line = |name: &str, points: &[DVec2]| {
        let points = points.iter().map(|&v| warp.at(name, v));
        points.collect::<Result<Vec<_>>>()
    };
    let mut areas = Vec::new();
    let of = |layer: Layer, areas| std::iter::repeat(layer).zip(areas);
    let named = of(Layer::Kingdoms, &all.kingdoms).chain(of(Layer::Nations, &all.nations));
    for (layer, a) in named.chain(of(Layer::Control, &all.control)) {
        let (layer, color) = match (a.color, &a.side) {
            (Some(color), None) => (layer, color),
            (None, Some(side)) => {
                let side = SIDES.iter().find(|s| s.0 == side);
                let side = side.with_context(|| format!("'{}' is on no known side", a.name))?;
                (Layer::Control, side.1)
            }
            _ => bail!("'{}' needs a color or a side", a.name),
        };
        ensure!(a.area.len() >= 3, "'{}' is no area", a.name);
        ensure!(
            color.iter().fold(0.0_f32, |m, &c| m.max(c)) == 1.0,
            "the strongest part of the color of '{}' must be 1",
            a.name
        );
        areas.push(Area {
            layer,
            name: a.name.clone(),
            color,
            outline: line(&a.name, &a.area)?,
            label: line(&a.name, &a.label)?,
        });
    }
    Ok(Lore {
        tags,
        entries,
        areas,
    })
}

fn date(parts: &[i32]) -> Result<RosharDate> {
    let part = |i: usize| match parts.get(i) {
        None => Ok(0),
        Some(&v @ 1..=10) => Ok(v as u8),
        Some(v) => bail!("no such date: {parts:?} ({v})"),
    };
    let date = RosharDate {
        year: *parts.first().context("the date is empty")?,
        month: part(1)?,
        week: part(2)?,
        day: part(3)?,
    };
    ensure!(
        parts.len() <= 4 && date.is_valid(),
        "no such date: {parts:?}"
    );
    Ok(date)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::Water;
    use roshar_pack::{WORLD_HEIGHT_M, WORLD_WIDTH_M};

    fn lore(text: &str) -> Result<Lore> {
        let mut file: LoreFile = toml::from_str(text).unwrap();
        file.warp = Some(Warp {
            step: 1024.0,
            world_km: vec![vec![DVec2::ZERO]],
        });
        build(file, &[])
    }

    const PLACE: &str =
        "[[places]]\nid = 'a'\nname = 'A'\ntext = 'A.'\nkind = 'city'\nmap = [1, 2]\n";

    #[test]
    fn broken_references_are_refused() {
        assert!(lore(PLACE).is_ok());
        for (line, complaint) in [
            ("related = ['events/none']", "missing"),
            ("related = ['places/a']", "itself"),
            ("settlement = 'Nowhere'", "names no town"),
            ("pos = [1, 1]\nrelated = ['places/b']", "missing"),
            ("coppermind = 'Two words'", "no page address"),
        ] {
            let error = lore(&format!("{PLACE}{line}")).expect_err(line);
            assert!(error.to_string().contains(complaint), "{error}");
        }
        assert!(lore(&format!("{PLACE}{PLACE}")).is_err(), "same id twice");
        let event = |line: &str| {
            lore(&format!(
                "[[events]]\nid = 'e'\nname = 'E'\ntext = 'E.'\n{line}"
            ))
        };
        assert!(event("date = [1173, 10, 10, 5]\ntags = []").is_ok());
        assert!(event("date = [1173, 1, 1, 6]\ntags = []").is_err());
        assert!(event("date = [1173, 11]\ntags = []").is_err());
        assert!(event("date = [1173]\ntags = ['x']").is_err());
    }

    #[test]
    fn the_lore_of_roshar_is_complete() {
        let world = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../world");
        let source = crate::load_world_source(&world).unwrap();
        let lore = &source.lore;
        let count = |f: fn(&LoreKind) -> bool| lore.entries.iter().filter(|e| f(&e.kind)).count();
        assert!(count(|k| matches!(k, LoreKind::Place(_))) >= 115);
        assert!(count(|k| matches!(k, LoreKind::Event(_))) >= 178);
        assert!(count(|k| matches!(k, LoreKind::Character)) >= 20);
        assert_eq!(count(|k| matches!(k, LoreKind::Group)), 2);

        // A relation shows on both sides, and events are in order.
        for (i, e) in lore.entries.iter().enumerate() {
            for &r in &e.related {
                assert!(lore.entries[r as usize].related.contains(&(i as u16)));
            }
        }
        let events: Vec<_> = lore.entries.iter().filter_map(LoreEntry::event).collect();
        assert!(events.is_sorted_by_key(|e| e.date));

        // Story line tags are named after a person or a group.
        for t in lore.tags.iter().filter(|t| !t.book && t.id != "history") {
            let found = ["characters", "groups"].map(|f| lore.find(&format!("{f}/{}", t.id)));
            assert!(found.iter().any(Option::is_some), "tag '{}'", t.id);
        }
        // The events after the year 1173 begins name the book they are from.
        for e in lore.entries.iter() {
            if let Some(ev) = e.event().filter(|ev| ev.date.year >= 1173) {
                let book = ev.tags.iter().any(|&t| lore.tags[t as usize].book);
                assert!(book, "{} has no book", e.id);
            }
        }
        // Land places are on land and seas in the sea. Shadesmar has it the other way round, and the
        // generator checks the towns, some of them ports, against the finer coast it solves.
        let coast = &source.terrain.coast;
        let in_town = |p: DVec2| source.settlements.iter().any(|s| s.pos == p);
        for (e, p) in lore.entries.iter().filter_map(|e| Some((e, e.place()?))) {
            let size = DVec2::new(WORLD_WIDTH_M, WORLD_HEIGHT_M);
            assert!(
                p.pos.cmpgt(DVec2::ZERO).all() && p.pos.cmplt(size).all(),
                "{}",
                e.id
            );
            let water = coast.at(p.pos).1;
            let right = match p.kind {
                _ if p.shadesmar || in_town(p.pos) => true,
                PlaceKind::Sea | PlaceKind::Islands => water == Some(Water::Sea),
                PlaceKind::Lake => water == Some(Water::Purelake),
                _ => water.is_none(),
            };
            assert!(right, "{} at {} is in {water:?}", e.id, p.pos);
        }
        // What happened at sea and on the Purelake; all else is on land.
        let afloat = [
            "events/ishikk",
            "events/shallan-sees-pattern",
            "events/winds-pleasure-attacked",
            "events/szeth-joins-the-skybreakers",
            "events/first-dreams-discovered",
        ];
        for (e, ev) in lore.entries.iter().filter_map(|e| Some((e, e.event()?))) {
            if let Some(pos) = ev.pos.filter(|&p| !ev.shadesmar && !in_town(p)) {
                let water = coast.at(pos).1;
                let at_sea = afloat.contains(&e.id.as_str());
                assert_eq!(water.is_some(), at_sea, "{} at {pos}: {water:?}", e.id);
            }
        }
        // What happened in a town is in that town here, wherever it stands.
        for (event, town) in [
            ("gavilars-assassination", "Kholinar"),
            ("kaladin-is-born", "Hearthstone"),
            ("battle-of-narak-and-the-everstorm", "Narak (Stormseat)"),
            ("disadvantaged-duel", "Alethi Warcamps"),
            ("wandersail-arrival", "Akinah"),
        ] {
            let e = &lore.entries[lore.find(&format!("events/{event}")).unwrap()];
            let town = source.settlements.iter().find(|s| s.name == town).unwrap();
            assert_eq!(e.event().unwrap().pos, Some(town.pos), "{event}");
        }
        // The battles for the plateaus are fought on the Shattered Plains.
        let plains = &source.terrain.shattered;
        for event in [
            "battle-of-the-tower",
            "chasmfiend-hunt-disaster",
            "shallan-and-kaladin-in-the-chasms",
        ] {
            let e = &lore.entries[lore.find(&format!("events/{event}")).unwrap()];
            let km = e.event().unwrap().pos.unwrap().distance(plains.center) / 1000.0;
            assert!(km < plains.radius_km, "{event} is {km:.0} km from Narak");
        }
        // Every Oathgate city is a place that can be read about, except the lost one in Shinovar.
        for (i, s) in source.settlements.iter().enumerate() {
            let known = (lore.entries.iter())
                .filter_map(LoreEntry::place)
                .any(|p| p.settlement == Some(i as u16));
            let lost = s.name == "Shinovar Oathgate";
            assert!(known || !s.has_oathgate || lost, "{} has no text", s.name);
        }
    }
}
