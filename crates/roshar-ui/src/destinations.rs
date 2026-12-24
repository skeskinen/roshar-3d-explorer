//! The places of the World Atlas and the views they open with.

use glam::{DVec2, DVec3};
use roshar_gen::camera_ground_z as sample_ground;
use roshar_pack::{WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack};
use roshar_render::View;

/// Curated canonical Roshar destination in the World Atlas drawer.
#[derive(Clone, Debug)]
pub struct Destination {
    pub name: &'static str,
    pub region: &'static str,
    pub blurb: &'static str,
    pub hotkey: Option<&'static str>,
    pub kind: DestKind,
}

#[derive(Clone, Copy, Debug)]
pub enum DestKind {
    Orbital,
    RegionalEast,
    Urithiru,
    Kholinar,
    Yeddaw,
    Azimir,
    Kharbranth,
    ThaylenCity,
    Akinah,
    ReluNa,
    Kasitor,
    Rathalas,
    NightwatcherValley,
    Narak,
    AlethiWarcamps,
    Purelake,
    Shinovar,
    FrostlandsCrypts,
    HorneaterPeaks,
    Vedenar,
    RallElorim,
    ChasmFloor,
    Hearthstone,
    MistedPass,
    RiverLait,
    ShepherdHut,
}

pub fn curated_destinations() -> Vec<Destination> {
    vec![
        Destination {
            name: "Orbital Roshar",
            region: "Whole Continent",
            blurb: "3,200 km orbital view of all 240 regions",
            hotkey: Some("1"),
            kind: DestKind::Orbital,
        },
        Destination {
            name: "Urithiru",
            region: "Tower Mountains",
            blurb: "West-facing 10 tiers, Oathgates & warmth corona",
            hotkey: Some("2"),
            kind: DestKind::Urithiru,
        },
        Destination {
            name: "Yeddaw",
            region: "Tashikk",
            blurb: "Shardblade-carved spiral canyon city",
            hotkey: Some("3"),
            kind: DestKind::Yeddaw,
        },
        Destination {
            name: "Azimir",
            region: "Azir",
            blurb: "12-buttressed Oathgate Dome & Bronze Palace",
            hotkey: Some("4"),
            kind: DestKind::Azimir,
        },
        Destination {
            name: "Kharbranth",
            region: "City of Bells",
            blurb: "Polychrome cliff-bowl harbor & white Conclave",
            hotkey: Some("5"),
            kind: DestKind::Kharbranth,
        },
        Destination {
            name: "Thaylen City",
            region: "Thaylenah",
            blurb: "Stepped bay, bronze wall breach & Herald Temples",
            hotkey: Some("6"),
            kind: DestKind::ThaylenCity,
        },
        Destination {
            name: "Narak (Stormseat)",
            region: "Shattered Plains",
            blurb: "Four chasm-separated bridged plateaus & Oathgate",
            hotkey: Some("7"),
            kind: DestKind::Narak,
        },
        Destination {
            name: "Purelake (Fu Abra)",
            region: "The Purelake",
            blurb: "Rockbud-domed water dwellings & moored rafts",
            hotkey: Some("8"),
            kind: DestKind::Purelake,
        },
        Destination {
            name: "Shinovar (Ayabiza)",
            region: "Shinovar",
            blurb: "Sacred soil, clay-timber cottages & oak orchards",
            hotkey: Some("9"),
            kind: DestKind::Shinovar,
        },
        Destination {
            name: "Akinah",
            region: "Northern Aimia",
            blurb: "40-ft sea-spike ring & 10-petaled ruin rosette",
            hotkey: Some("0"),
            kind: DestKind::Akinah,
        },
        Destination {
            name: "Relu-na",
            region: "Reshi Isles",
            blurb: "Living Tai-na greatshell island & turquoise shoals",
            hotkey: None,
            kind: DestKind::ReluNa,
        },
        Destination {
            name: "Kholinar",
            region: "Alethkar",
            blurb: "Windblades, Royal Palace, Sunwalk & Impossible Falls",
            hotkey: None,
            kind: DestKind::Kholinar,
        },
        Destination {
            name: "Alethi Warcamps",
            region: "Shattered Plains",
            blurb: "Ten camps in craters, the bridge yards and the king's palace",
            hotkey: None,
            kind: DestKind::AlethiWarcamps,
        },
        Destination {
            name: "Kasitor",
            region: "Iri",
            blurb: "Golden coastal skyline & 4 Cusicesh bay pedestals",
            hotkey: None,
            kind: DestKind::Kasitor,
        },
        Destination {
            name: "Rathalas (The Rift)",
            region: "Alethkar",
            blurb: "Rugged -85 m V-canyon opening to Sea of Spears",
            hotkey: None,
            kind: DestKind::Rathalas,
        },
        Destination {
            name: "The Valley",
            region: "Nightwatcher's Forest",
            blurb: "Mist-shrouded closed-canopy horseshoe rainforest",
            hotkey: None,
            kind: DestKind::NightwatcherValley,
        },
        Destination {
            name: "The Shallow Crypts",
            region: "Frostlands",
            blurb: "Snowy granite tundra & fortified southern port",
            hotkey: None,
            kind: DestKind::FrostlandsCrypts,
        },
        Destination {
            name: "Horneater Peaks",
            region: "Unkalaki Calderas",
            blurb: "Obsidian volcanic craters & warm emerald pools",
            hotkey: None,
            kind: DestKind::HorneaterPeaks,
        },
        Destination {
            name: "Vedenar",
            region: "Jah Keved",
            blurb: "Hexagonal Tarat Sea capital, Oathgate & naval docks",
            hotkey: None,
            kind: DestKind::Vedenar,
        },
        Destination {
            name: "Rall Elorim",
            region: "Iri",
            blurb: "City of Shadows under a roof of rock & waterfalls",
            hotkey: None,
            kind: DestKind::RallElorim,
        },
        Destination {
            name: "Chasm Floor",
            region: "Shattered Plains",
            blurb: "Vines, pools & what the highstorms left behind",
            hotkey: None,
            kind: DestKind::ChasmFloor,
        },
        Destination {
            name: "Hearthstone",
            region: "Northern Alethkar",
            blurb: "Hilltop manor, cobbled square & terraced lavis farms",
            hotkey: None,
            kind: DestKind::Hearthstone,
        },
        Destination {
            name: "Misted Mtns Pass",
            region: "Shinovar Border",
            blurb: "Sharp E-to-W rain-shadow over highstorm barrier",
            hotkey: None,
            kind: DestKind::MistedPass,
        },
        Destination {
            name: "Alethi River Lait",
            region: "Alethkar",
            blurb: "Sheltered river valley & terraced farming village",
            hotkey: None,
            kind: DestKind::RiverLait,
        },
        Destination {
            name: "Shepherd's Hut",
            region: "Eastern Wilderness",
            blurb: "Lone storm-buttressed hut, cistern & chull pen",
            hotkey: None,
            kind: DestKind::ShepherdHut,
        },
        Destination {
            name: "Eastern Roshar",
            region: "Regional Overview",
            blurb: "450 km flight over Alethkar, Frostlands & Plains",
            hotkey: None,
            kind: DestKind::RegionalEast,
        },
    ]
}

/// Helper to build a scenic `View` looking at `target` from `eye`.
pub fn look_at(eye: DVec3, target: DVec3, fov_deg: f32, aspect: f32, time: f32) -> View {
    let d = target - eye;
    let horiz = d.truncate().length();
    let yaw = d.y.atan2(d.x) as f32;
    let pitch = d.z.atan2(horiz.max(1e-3)).clamp(-1.54, 1.54) as f32;
    View {
        eye,
        yaw,
        pitch,
        fov: fov_deg.to_radians(),
        aspect,
        time,
    }
}

fn find_site(world: &WorldPack, needle: &str) -> Option<DVec2> {
    let lower = needle.to_ascii_lowercase();
    world
        .spots
        .iter()
        .find(|s| s.name.to_ascii_lowercase().contains(&lower))
        .map(|s| s.center)
        .or_else(|| {
            world
                .settlements
                .iter()
                .find(|s| s.name.to_ascii_lowercase().contains(&lower))
                .map(|s| s.pos)
        })
        .or_else(|| {
            world
                .landmarks
                .iter()
                .find(|l| l.name.to_ascii_lowercase().contains(&lower))
                .map(|l| l.pos.truncate())
        })
        .or_else(|| {
            world
                .nations
                .iter()
                .find(|n| {
                    n.name.to_ascii_lowercase().contains(&lower)
                        || n.slug.to_ascii_lowercase().contains(&lower)
                })
                .map(|n| n.center)
        })
}

pub fn safe_eye(world: &WorldPack, xy: DVec2, z: f64, clearance: f64) -> DVec3 {
    let gz = sample_ground(world, xy);
    DVec3::new(xy.x, xy.y, z.max(gz + clearance))
}

pub fn destination_view(world: &WorldPack, kind: DestKind, aspect: f32, time: f32) -> View {
    match kind {
        DestKind::Orbital => View {
            eye: DVec3::new(WORLD_WIDTH_M * 0.50, WORLD_HEIGHT_M * 0.14, 3_200_000.0),
            yaw: 90.0_f32.to_radians(),
            pitch: -72.0_f32.to_radians(),
            fov: 62.0_f32.to_radians(),
            aspect,
            time,
        },
        DestKind::RegionalEast => {
            let target = DVec3::new(4_180_000.0, 1_150_000.0, 180.0);
            let eye = DVec3::new(4_150_000.0, 520_000.0, 460_000.0);
            look_at(eye, target, 55.0, aspect, time)
        }
        DestKind::Urithiru => {
            // Across the plaza and its ten Oathgates.
            let p = find_site(world, "urithiru").unwrap_or(DVec2::new(2_420_736.0, 1_257_472.0));
            let base = p.extend(sample_ground(world, p));
            let eye = base + DVec3::new(-1_610.0, -720.0, 330.0);
            let target = base + DVec3::new(-120.0, 10.0, 260.0);
            look_at(eye, target, 50.0, aspect, time)
        }
        DestKind::Yeddaw => {
            let p = find_site(world, "yeddaw").unwrap_or(DVec2::new(1_765_376.0, 1_044_480.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-430.0, -390.0), gz + 175.0, 80.0);
            look_at(eye, DVec3::new(p.x, p.y, gz - 4.0), 56.0, aspect, time)
        }
        DestKind::Azimir => {
            let p = find_site(world, "azimir").unwrap_or(DVec2::new(1_937_408.0, 1_126_400.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(560.0, -520.0), gz + 215.0, 90.0);
            look_at(
                eye,
                DVec3::new(p.x + 80.0, p.y - 60.0, gz + 35.0),
                55.0,
                aspect,
                time,
            )
        }
        DestKind::Kharbranth => {
            let p = find_site(world, "kharbranth").unwrap_or(DVec2::new(3_083_650.0, 839_800.0));
            let eye = safe_eye(world, p + DVec2::new(-310.0, -275.0), 128.0, 45.0);
            look_at(
                eye,
                DVec3::new(p.x + 185.0, p.y + 250.0, 120.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::ThaylenCity => {
            let p = find_site(world, "thaylen").unwrap_or(DVec2::new(3_157_150.0, 472_000.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-780.0, -140.0), 155.0, 60.0);
            look_at(
                eye,
                DVec3::new(p.x + 160.0, p.y, gz + 32.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::Narak => {
            let p = find_site(world, "narak").unwrap_or(DVec2::new(4_501_504.0, 937_984.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-640.0, -620.0), gz + 360.0, 140.0);
            look_at(
                eye,
                DVec3::new(p.x + 20.0, p.y, gz + 12.0),
                55.0,
                aspect,
                time,
            )
        }
        DestKind::Purelake => {
            let p = find_site(world, "fu abra")
                .or_else(|| find_site(world, "purelake"))
                .unwrap_or(DVec2::new(2_281_472.0, 1_691_648.0));
            let eye = DVec3::new(p.x - 105.0, p.y - 95.0, 24.0);
            look_at(
                eye,
                DVec3::new(p.x + 10.0, p.y + 8.0, 3.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::Shinovar => {
            let p = find_site(world, "ayabiza").unwrap_or(DVec2::new(1_008_904.0, 1_903_948.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(225.0, -235.0), gz + 54.0, 32.0);
            look_at(
                eye,
                DVec3::new(p.x - 15.0, p.y + 20.0, gz + 14.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::Akinah => {
            let p = find_site(world, "akinah").unwrap_or(DVec2::new(419_060.0, 1_496_828.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(240.0, -1_520.0), 135.0, 45.0);
            look_at(eye, DVec3::new(p.x, p.y, gz + 6.0), 55.0, aspect, time)
        }
        DestKind::ReluNa => {
            let p = find_site(world, "relu-na")
                .or_else(|| find_site(world, "tai-na"))
                .unwrap_or(DVec2::new(2_666_496.0, 2_281_472.0));
            let gz = sample_ground(world, p);
            let eye = DVec3::new(p.x + 210.0, p.y - 520.0, 145.0);
            look_at(
                eye,
                DVec3::new(p.x, p.y, gz * 0.45 + 14.0),
                55.0,
                aspect,
                time,
            )
        }
        DestKind::Kholinar => {
            let p = find_site(world, "kholinar").unwrap_or(DVec2::new(4_108_288.0, 1_699_840.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-820.0, -1_020.0), gz + 330.0, 80.0);
            look_at(
                eye,
                DVec3::new(p.x + 20.0, p.y - 40.0, gz + 10.0),
                55.0,
                aspect,
                time,
            )
        }
        DestKind::AlethiWarcamps => {
            let p = find_site(world, "warcamp").unwrap_or(DVec2::new(4_362_240.0, 970_752.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(1_100.0, -520.0), gz + 430.0, 22.0);
            look_at(
                eye,
                DVec3::new(p.x - 60.0, p.y + 160.0, gz),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::Kasitor => {
            let p = find_site(world, "kasitor").unwrap_or(DVec2::new(1_272_050.0, 2_383_500.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-760.0, 580.0), 108.0, 35.0);
            look_at(
                eye,
                DVec3::new(p.x - 160.0, p.y + 135.0, gz + 20.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::Rathalas => {
            // From above the lake, into the cleft.
            let p = find_site(world, "rathalas").unwrap_or(DVec2::new(4_126_100.0, 1_270_300.0));
            let gz = sample_ground(world, p + DVec2::new(-1_100.0, -260.0));
            look_at(
                DVec3::new(p.x - 930.0, p.y - 150.0, gz + 128.0),
                DVec3::new(p.x - 120.0, p.y + 14.0, gz + 38.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::NightwatcherValley => {
            let core = DVec2::new(2_347_008.0, 1_105_920.0);
            let dir_ne = DVec2::new(0.819152, 0.573576);
            let eye_xy = core + dir_ne * 1_850.0;
            let gz = sample_ground(world, eye_xy);
            let eye = DVec3::new(eye_xy.x, eye_xy.y, gz + 108.0);
            let target_xy = core - dir_ne * 250.0;
            let tz = sample_ground(world, target_xy);
            look_at(
                eye,
                DVec3::new(target_xy.x, target_xy.y, tz + 12.0),
                58.0,
                aspect,
                time,
            )
        }
        DestKind::FrostlandsCrypts => {
            let p =
                find_site(world, "shallow crypts").unwrap_or(DVec2::new(4_388_550.0, 443_600.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-240.0, -490.0), 82.0, 32.0);
            look_at(
                eye,
                DVec3::new(p.x + 40.0, p.y + 60.0, gz + 16.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::HorneaterPeaks => {
            let (p, tz, _) = roshar_gen::find_horneater_pool_vista(world);
            let gz = (tz as f64).max(sample_ground(world, p));
            let eye = safe_eye(world, p + DVec2::new(-165.0, -135.0), gz + 65.0, 28.0);
            look_at(eye, DVec3::new(p.x, p.y, gz + 6.0), 56.0, aspect, time)
        }
        DestKind::Vedenar => {
            let p = find_site(world, "vedenar").unwrap_or(DVec2::new(3_303_600.0, 1_096_000.0));
            let eye = safe_eye(world, p + DVec2::new(-520.0, -30.0), 235.0, 65.0);
            look_at(eye, DVec3::new(p.x, p.y + 440.0, 40.0), 56.0, aspect, time)
        }
        DestKind::RallElorim => {
            let p = find_site(world, "rall elorim").unwrap_or(DVec2::new(1_615_500.0, 2_635_500.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-1_150.0, -420.0), gz + 142.0, 60.0);
            look_at(eye, DVec3::new(p.x, p.y, gz + 105.0), 56.0, aspect, time)
        }
        DestKind::ChasmFloor => {
            let p = DVec2::new(4_430_700.0, 949_783.0);
            let eye = p.extend(sample_ground(world, p) + 2.6);
            let ahead = DVec2::from_angle(-24f64.to_radians()) * 60.0;
            look_at(eye, eye + ahead.extend(14.0), 60.0, aspect, time)
        }
        DestKind::Hearthstone => {
            let p = find_site(world, "hearthstone").unwrap_or(DVec2::new(3_925_000.0, 1_915_000.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-230.0, -210.0), gz + 86.0, 28.0);
            look_at(eye, DVec3::new(p.x, p.y, gz + 12.0), 56.0, aspect, time)
        }
        DestKind::MistedPass => {
            let p = DVec2::new(1_351_680.0, 1_662_976.0);
            let gz = sample_ground(world, p);
            let eye = safe_eye(
                world,
                p + DVec2::new(2_800.0, -1_200.0),
                gz + 1_150.0,
                260.0,
            );
            look_at(
                eye,
                DVec3::new(p.x - 1_500.0, p.y, gz - 120.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::RiverLait => {
            let (p, tz) = roshar_gen::find_river_lait_vista(world);
            let gz = (tz as f64).max(sample_ground(world, p));
            let eye = safe_eye(world, p + DVec2::new(-145.0, -105.0), gz + 48.0, 22.0);
            look_at(
                eye,
                DVec3::new(p.x + 15.0, p.y + 10.0, gz + 4.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::ShepherdHut => {
            let p = roshar_gen::find_nearest_shepherd_hut(
                world,
                DVec2::new(3_950_000.0, 1_550_000.0),
                5_000.0,
            )
            .map(|h| h.0)
            .unwrap_or(DVec2::new(3_950_000.0, 1_550_000.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-32.0, -26.0), gz + 12.5, 6.0);
            look_at(eye, DVec3::new(p.x, p.y, gz + 2.5), 56.0, aspect, time)
        }
    }
}
