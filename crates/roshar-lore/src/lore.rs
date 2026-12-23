//! Loader for `world/lore/`: places, events, people and groups, with every reference checked.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use glam::Vec2;
use roshar_pack::{
    Event, Lore, LoreEntry, LoreKind, LoreTag, Place, PlaceKind, RosharDate, Settlement,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

/// Size of the map that `map` positions refer to.
pub const MAP_SIZE: Vec2 = Vec2::new(1024.0, 512.0);

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct LoreFile {
    tags: Vec<TagDef>,
    places: Vec<PlaceDef>,
    events: Vec<EventDef>,
    characters: Vec<EntryDef>,
    groups: Vec<EntryDef>,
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
    map: [f32; 2],
    settlement: Option<String>,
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
    map: Option<[f32; 2]>,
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
        let settlement = match &p.settlement {
            None => None,
            Some(name) => Some(
                (settlements.iter().position(|s| s.name == *name))
                    .with_context(|| format!("place '{}' names no town: '{name}'", p.id))?
                    as u16,
            ),
        };
        let place = Place {
            kind,
            shadesmar: p.shadesmar,
            map: map_position(&p.id, p.map)?,
            settlement,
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
        let event = Event {
            date: date(&e.date).with_context(|| format!("event '{}'", e.id))?,
            circa: e.circa,
            chapter: e.chapter,
            tags,
            shadesmar: e.shadesmar,
            map: e.map.map(|m| map_position(&e.id, m)).transpose()?,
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
    Ok(Lore { tags, entries })
}

fn map_position(id: &str, map: [f32; 2]) -> Result<Vec2> {
    let p = Vec2::from(map);
    ensure!(
        p.cmpge(Vec2::ZERO).all() && p.cmple(MAP_SIZE).all(),
        "'{id}' is outside the map at {p}"
    );
    Ok(p)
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

    fn lore(text: &str) -> Result<Lore> {
        build(toml::from_str(text).unwrap(), &[])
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
