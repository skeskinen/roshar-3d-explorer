//! Camera views for what there is to read about: close by, and from the height of the map.

use glam::DVec2;
use roshar_gen::camera_ground_z as sample_ground;
use roshar_pack::{LoreEntry, PlaceKind, SettlementKind, WorldPack};
use roshar_render::View;

use crate::{
    destinations::{DestKind, destination_view, look_at, safe_eye},
    outlook,
    realm::{Realm, is_in_shadesmar},
};

/// Pixels of the pictures in `world/pictures`.
pub const PICTURE_SIZE: (u32, u32) = (480, 270);

/// Places with a view chosen by hand.
const CHOSEN: [(&str, DestKind); 18] = [
    ("urithiru", DestKind::Urithiru),
    ("kholinar", DestKind::Kholinar),
    ("yeddaw", DestKind::Yeddaw),
    ("azimir", DestKind::Azimir),
    ("kharbranth", DestKind::Kharbranth),
    ("thaylen-city", DestKind::ThaylenCity),
    ("akinah", DestKind::Akinah),
    ("kasitor", DestKind::Kasitor),
    ("rathalas", DestKind::Rathalas),
    ("valley", DestKind::NightwatcherValley),
    ("narak", DestKind::Narak),
    ("warcamps", DestKind::AlethiWarcamps),
    ("purelake", DestKind::Purelake),
    ("shallow-crypts", DestKind::FrostlandsCrypts),
    ("horneater-peaks", DestKind::HorneaterPeaks),
    ("vedenar", DestKind::Vedenar),
    ("rall-elorim", DestKind::RallElorim),
    ("hearthstone", DestKind::Hearthstone),
];

/// Seas with no land in sight. From above they would be nothing but blue.
const OPEN_SEAS: [&str; 4] = [
    "endless-ocean",
    "northern-depths",
    "ocean-of-origins",
    "steamwaterocean",
];

/// Where an entry is and how far it reaches, in metres. `is_in_shadesmar` tells in which world.
pub fn position(entry: &LoreEntry) -> Option<(DVec2, f64)> {
    if let Some(p) = entry.place() {
        return Some(match p.label.as_slice() {
            [first, .., last] => {
                let middle = p.label[p.label.len() / 2];
                let least = if p.shadesmar { 0.0 } else { 150_000.0 };
                (middle, first.distance(*last).max(least))
            }
            _ => (p.pos, 0.0),
        });
    }
    Some((entry.event()?.pos?, 0.0))
}

/// The place with a town, or in Shadesmar any at one point, closest to an event, if it happened there.
fn scene_of<'a>(world: &'a WorldPack, entry: &LoreEntry) -> Option<&'a LoreEntry> {
    let event = entry.event()?;
    let at = event.pos?;
    let distance = |e: &LoreEntry| {
        // Everything at one point in Shadesmar is a town, a gate or the like.
        let place = (e.place())
            .filter(|p| p.shadesmar == event.shadesmar)
            .filter(|p| p.settlement.is_some() || (p.shadesmar && p.label.len() < 2));
        place.map_or(f64::INFINITY, |p| p.pos.distance(at))
    };
    let near = (world.lore.entries.iter()).min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
    (distance(near) < 12_000.0).then_some(near)
}

/// Name of the picture that goes with an entry, a file in `world/pictures` without its ending.
pub fn picture(world: &WorldPack, entry: &LoreEntry) -> Option<String> {
    let place = scene_of(world, entry).unwrap_or(entry);
    place.place()?;
    Some(place.id.strip_prefix("places/")?.to_string())
}

/// A view from map height with the entry in the middle of what a panel `covered` pixels wide of
/// `width` at the left leaves free. It keeps as much as it can of the view `from`.
pub fn map_view(
    world: &WorldPack,
    entry: &LoreEntry,
    from: &View,
    (covered, below): (f32, f32),
) -> Option<View> {
    let (centre, extent) = position(entry)?;
    let mut view = View {
        pitch: (from.pitch).clamp(-80_f32.to_radians(), -48_f32.to_radians()),
        ..*from
    };
    let now = from.eye.z / -(view.pitch.sin() as f64);
    let distance = now.clamp(
        (extent * 1.2).max(260_000.0),
        (extent * 2.4).max(1_000_000.0),
    );
    let half_width = distance * (view.fov as f64 * 0.5).tan() * view.aspect as f64;
    let aside = half_width * covered.min(0.6) as f64;
    let realm = Realm::of(is_in_shadesmar(entry));
    let target = centre.extend(realm.ground(world, centre));
    let lower = distance * (view.fov as f64 * 0.5).tan() * below as f64;
    let up = view.right().cross(view.forward()).as_dvec3();
    view.eye = target
        - view.forward().as_dvec3() * distance
        - view.right().as_dvec3() * aside
        - up * lower;
    Some(view)
}

/// A view of a town that has no entry.
pub fn town_view(world: &WorldPack, town: usize, aspect: f32, time: f32) -> View {
    let town = &world.settlements[town];
    let chosen = [
        ("Ayabiza", DestKind::Shinovar),
        ("Fu Abra", DestKind::Purelake),
        ("Relu-na", DestKind::ReluNa),
    ];
    if let Some((_, kind)) = chosen.iter().find(|(name, _)| town.name.starts_with(name)) {
        return destination_view(world, *kind, aspect, time);
    }
    if let Some(view) = outlook::town(world, town, aspect, time) {
        return view;
    }
    let ground = sample_ground(world, town.pos);
    let eye = safe_eye(
        world,
        town.pos + DVec2::new(-260.0, -250.0),
        ground + 115.0,
        45.0,
    );
    look_at(eye, town.pos.extend(ground + 10.0), 55.0, aspect, time)
}

/// Where to stand to see a place, relative to it, how high, and to which height to look.
const STANDS: [(&str, DVec2, f64, f64); 8] = [
    ("dalinars-camp", DVec2::new(250.0, -150.0), 85.0, 0.0),
    ("sadeass-camp", DVec2::new(420.0, -70.0), 62.0, 0.0),
    ("pinnacle", DVec2::new(-250.0, -130.0), 105.0, 0.0),
    ("dueling-arena", DVec2::new(-120.0, -105.0), 85.0, 0.0),
    ("celebrant", DVec2::new(410.0, 470.0), 60.0, 0.0),
    ("lasting-integrity", DVec2::new(230.0, -330.0), 285.0, 60.0),
    (
        "nohadons-stairways",
        DVec2::new(-560.0, -640.0),
        215.0,
        50.0,
    ),
    ("riinos-lighthouse", DVec2::new(66.0, -88.0), 14.0, 17.0),
];
/// The same for the far side of every Oathgate.
const GATE_STAND: (DVec2, f64, f64) = (DVec2::new(95.0, -110.0), 62.0, 14.0);

/// The view that "Fly there" ends in, and that the picture of a place shows.
pub fn close_view(world: &WorldPack, entry: &LoreEntry, aspect: f32, time: f32) -> Option<View> {
    let entry = scene_of(world, entry).unwrap_or(entry);
    let (centre, extent) = position(entry)?;
    let slug = entry.id.strip_prefix("places/");
    if let Some((_, kind)) = CHOSEN.iter().find(|(id, _)| Some(*id) == slug) {
        return Some(destination_view(world, *kind, aspect, time));
    }
    let realm = Realm::of(is_in_shadesmar(entry));
    let ground = realm.ground(world, centre);
    let look = |from: DVec2, height: f64, up: f64| {
        let eye = realm.above(world, centre + from, ground + height, height * 0.4);
        look_at(eye, centre.extend(ground + up), 55.0, aspect, time)
    };
    if slug.is_some_and(|slug| OPEN_SEAS.contains(&slug)) {
        return Some(look(DVec2::new(-90.0, -600.0), 60.0, 0.0));
    }
    if let Some((_, from, height, up)) = STANDS.iter().find(|(id, ..)| Some(*id) == slug) {
        return Some(look(*from, *height, *up));
    }
    if slug == Some("klna") {
        // Over its shipyards.
        let eye = centre + DVec2::new(-268.0, 212.0);
        let eye = realm.above(world, eye, ground + 34.0, 12.0);
        let to = centre + DVec2::new(-400.0, 312.0);
        return Some(look_at(eye, to.extend(ground), 55.0, aspect, time));
    }
    if realm.shadesmar && entry.place().is_some_and(|p| p.kind == PlaceKind::Oathgate) {
        let (from, height, up) = GATE_STAND;
        return Some(look(from, height, up));
    }
    if extent > 0.0 {
        if realm.shadesmar {
            let sea = entry.place().is_some_and(|p| p.kind == PlaceKind::Sea);
            return outlook::view_there(world, sea, centre, extent * 0.5, aspect, time)
                .or_else(|| Some(look(DVec2::new(0.36, 0.52) * extent, extent * 0.36, 0.0)));
        }
        let kind = entry.place().map(|p| p.kind);
        let land = matches!(
            kind,
            Some(PlaceKind::Nation | PlaceKind::Region | PlaceKind::Mountains | PlaceKind::Islands)
        );
        // Of the Plains one sees most from high above.
        let land = land && slug != Some("shattered-plains");
        if land && let Some(view) = outlook::view(world, entry, centre, extent * 0.5, aspect, time)
        {
            return Some(view);
        }
        // From the south, with the light from the side.
        return Some(look(DVec2::new(-0.12, -0.62) * extent, extent * 0.42, 0.0));
    }
    if realm.shadesmar {
        if let Some(view) = outlook::view_there(world, false, centre, 40_000.0, aspect, time) {
            return Some(view);
        }
        // Towards the small sun, over beads and obsidian.
        return Some(look(DVec2::new(1_300.0, 1_900.0), 420.0, 90.0));
    }
    let place = entry.place();
    let town = place.and_then(|p| p.settlement);
    if town.is_none() && place.is_some_and(|p| p.kind == PlaceKind::Island) {
        if let Some(view) = outlook::view(world, entry, centre, 40_000.0, aspect, time) {
            return Some(view);
        }
        return Some(look(DVec2::new(-16_000.0, -42_000.0), 34_000.0, 0.0));
    }
    if let Some(i) = town
        && let Some(view) = outlook::town(world, &world.settlements[i as usize], aspect, time)
    {
        return Some(view);
    }
    let size = match town.map(|i| world.settlements[i as usize].kind) {
        Some(SettlementKind::Capital | SettlementKind::City) => 1.0,
        Some(_) => 0.55,
        None => 3.0,
    };
    Some(look(DVec2::new(-620.0, -600.0) * size, 270.0 * size, 15.0))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn every_entry_with_a_place_can_be_shown() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let Some(world) = crate::built_world() else {
            return;
        };
        let orbit = destination_view(&world, DestKind::Orbital, 1.6, 0.0);
        for entry in &world.lore.entries {
            let id = &entry.id;
            let Some((centre, extent)) = position(entry) else {
                assert!(close_view(&world, entry, 1.6, 0.0).is_none());
                continue;
            };
            let close = close_view(&world, entry, 1.6, 0.0).unwrap();
            let realm = Realm::of(is_in_shadesmar(entry));
            let ground = realm.ground(&world, close.eye.truncate());
            assert!(close.eye.z > ground + 1.7, "{id} is seen from under ground");
            assert!(close.pitch < 0.2, "{id} looks up to the sky");
            let away = close.eye.truncate().distance(centre);
            // Lake, mountains and a valley are looked at from a chosen spot of theirs.
            assert!(away < extent.max(60_000.0), "{id} is {away} m away");

            // In the middle of the right half when the left half is covered.
            let map = map_view(&world, entry, &orbit, (0.5, 0.0)).unwrap();
            let to = centre.extend(realm.ground(&world, centre)) - map.eye;
            let depth = to.dot(map.forward().as_dvec3());
            let half = depth * (map.fov as f64 * 0.5).tan() * map.aspect as f64;
            assert!((to.dot(map.right().as_dvec3()) / half - 0.5).abs() < 1e-3);
            assert!(to.dot(map.up().as_dvec3()).abs() < depth * 1e-3);

            if entry.place().is_some() {
                let file = format!("world/pictures/{}.jpg", picture(&world, entry).unwrap());
                assert!(root.join(&file).exists(), "{file}: roshar-view --pictures");
            }
        }
    }
}
