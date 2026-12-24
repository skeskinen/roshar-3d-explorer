//! Canonical political/ecological territory lookup (`nation_at`).
//!
//! Uses anisotropic multi-anchor Voronoi partitioning keyed by nation slug so narrow
//! mountain spines (Horneater Peaks, Misted Mountains, Tower Mountains), the Shattered
//! Plains corner, Purelake basin, islands (Aimia, Thaylenah, Reshi Isles), and large
//! kingdoms (Alethkar, Jah Keved, Frostlands, Azir) match the canonical Roshar map.
//!
//! `Territories` puts the borders of the map's nations before these zones.

use anyhow::{Context, Result};
use glam::DVec2;
use roshar_pack::{Area, Biome, Layer, NationMeta};

/// Pixel size in metres for the canonical `640 × 384` raster (`5,242,880 / 640 = 8192 m`).
const PX_M: f64 = 8_192.0;

/// Helper converting top-down `(px, img_y)` from the `640 × 384` crop into world metres `(x, y)`
/// (south-to-north).
#[inline]
const fn px_to_world(px: f64, img_y: f64) -> DVec2 {
    let ry = 383.0 - img_y;
    DVec2::new((px + 0.5) * PX_M, (ry + 0.5) * PX_M)
}

/// Anisotropic anchor: `(world_center, x_stretch, y_stretch, weight_scale)`.
/// Effective distance is `hypot((dx * x_stretch), (dy * y_stretch)) * weight_scale`.
struct Anchor {
    pos: DVec2,
    sx: f64,
    sy: f64,
    weight: f64,
}

impl Anchor {
    const fn new(px: f64, img_y: f64, sx: f64, sy: f64, weight: f64) -> Self {
        Self {
            pos: px_to_world(px, img_y),
            sx,
            sy,
            weight,
        }
    }

    #[inline]
    fn dist(&self, p: DVec2) -> f64 {
        let dx = (p.x - self.pos.x) * self.sx;
        let dy = (p.y - self.pos.y) * self.sy;
        dx.hypot(dy) * self.weight
    }
}

fn anchors_for_slug(slug: &str) -> &'static [Anchor] {
    match slug {
        "alethkar" => {
            const {
                &[
                    Anchor::new(498.0, 180.0, 1.0, 1.0, 0.85), // Kholinar heartland
                    Anchor::new(498.0, 150.0, 1.0, 1.0, 0.90), // Revolar north
                    Anchor::new(510.0, 218.0, 1.0, 1.0, 0.85), // Rathalas / central Alethkar
                    Anchor::new(462.0, 232.0, 1.0, 1.0, 0.92), // SW Alethkar
                    Anchor::new(556.0, 154.0, 1.0, 1.0, 0.95), // Varikev NE Alethkar
                ]
            }
        }
        "shattered_plains" => {
            const {
                &[
                    Anchor::new(540.0, 268.0, 1.15, 1.20, 0.92), // Shattered Plains & Narak / Warcamps
                ]
            }
        }
        "unclaimed_hills" => {
            const {
                &[
                    Anchor::new(572.0, 206.0, 1.0, 1.0, 0.92), // Unclaimed Hills north
                    Anchor::new(586.0, 232.0, 1.0, 1.0, 0.92), // Dawn's Shadow
                    Anchor::new(588.0, 278.0, 1.0, 1.0, 0.95), // New Natanan
                ]
            }
        }
        "frostlands" => {
            const {
                &[
                    Anchor::new(476.0, 294.0, 0.9, 1.0, 0.88), // Central Frostlands
                    Anchor::new(524.0, 314.0, 0.9, 1.0, 0.88), // Shallow Crypts / SE Frostlands
                    Anchor::new(445.0, 272.0, 1.0, 1.1, 0.95), // Karanak / NW Frostlands
                ]
            }
        }
        "jah_keved" => {
            const {
                &[
                    Anchor::new(400.0, 186.0, 1.0, 1.0, 0.85), // Valath / Elanar
                    Anchor::new(394.0, 238.0, 1.0, 1.0, 0.88), // Silnasen / Vedenar / Bavland
                    Anchor::new(420.0, 246.0, 1.0, 1.0, 0.92), // Dumadari
                ]
            }
        }
        "horneater_peaks" => {
            const {
                &[
                    // Narrow N-S volcanic spine between Jah Keved and Alethkar
                    Anchor::new(438.0, 180.0, 2.2, 0.95, 1.05),
                    Anchor::new(436.0, 208.0, 2.2, 0.95, 1.05),
                ]
            }
        }
        "urithiru_tower_mountains" => {
            const {
                &[
                    // Alpine massif around Urithiru & northern edge of The Valley / Bavland border
                    Anchor::new(296.0, 228.0, 1.1, 1.45, 0.95),
                    Anchor::new(335.0, 224.0, 1.0, 1.65, 1.05),
                ]
            }
        }
        "kharbranth" => {
            const {
                &[
                    // Compact coastal peninsula on southern Tarat Sea
                    Anchor::new(382.0, 286.0, 1.25, 1.35, 0.95),
                ]
            }
        }
        "thaylenah" => {
            const {
                &[
                    // Island kingdom south of Longbrow's Straits
                    Anchor::new(404.0, 330.0, 0.80, 1.45, 0.82),
                ]
            }
        }
        "purelake" => {
            const {
                &[
                    // Purelake basin
                    Anchor::new(278.0, 178.0, 0.90, 1.25, 0.88),
                ]
            }
        }
        "babatharnam" => {
            const {
                &[
                    Anchor::new(216.0, 170.0, 1.0, 1.15, 0.90), // Babatharnam / Panatham
                    Anchor::new(258.0, 156.0, 1.0, 1.50, 0.90), // Marabethia west-north shore
                    Anchor::new(294.0, 156.0, 0.90, 1.65, 0.86), // Marabethia east-north barrier separating Purelake from Reshi Sea
                    Anchor::new(272.0, 204.0, 1.0, 1.35, 0.95),  // Yulay / Fu Namir
                ]
            }
        }
        "tu_bayla" => {
            const {
                &[
                    Anchor::new(346.0, 178.0, 1.0, 1.0, 0.88), // Tu Bayla / Ru Parat
                    Anchor::new(354.0, 248.0, 1.0, 1.1, 0.92), // Triax / Tu Fallia
                ]
            }
        }
        "herdaz" => {
            const {
                &[
                    Anchor::new(466.0, 122.0, 0.85, 1.25, 0.86), // Herdaz / Mourn's Vault / Northgrip
                ]
            }
        }
        "azir" => {
            const {
                &[
                    Anchor::new(236.0, 232.0, 1.0, 1.0, 0.86), // Azir / Azimir / Zawfix west
                ]
            }
        }
        "emul_tukar_marat" => {
            const {
                &[
                    Anchor::new(266.0, 268.0, 0.95, 1.0, 0.88), // Emul / The Valley / Greater Hexi
                    Anchor::new(238.0, 282.0, 0.90, 1.1, 0.88), // Tukar / Sesemalex Dar
                    Anchor::new(294.0, 280.0, 0.95, 1.05, 0.88), // Marat
                ]
            }
        }
        "tashikk_west_makabak" => {
            const {
                &[
                    Anchor::new(192.0, 246.0, 1.0, 1.0, 0.88), // Tashikk / Yezier / Alm / Liafor / Desh
                    Anchor::new(164.0, 272.0, 1.0, 1.1, 0.92), // Steen / Icewater
                ]
            }
        }
        "shinovar" => {
            const {
                &[
                    // Sheltered green valley west of Misted Mountains
                    Anchor::new(124.0, 178.0, 1.15, 0.85, 0.84),
                    Anchor::new(126.0, 208.0, 1.15, 0.90, 0.86),
                ]
            }
        }
        "misted_mountains" => {
            const {
                &[
                    // High curved western barrier range between Shinovar and Iri/Babatharnam/Azir
                    Anchor::new(152.0, 158.0, 1.85, 1.0, 1.02),
                    Anchor::new(168.0, 196.0, 1.85, 0.95, 1.00),
                    Anchor::new(172.0, 222.0, 1.85, 1.10, 1.06),
                ]
            }
        }
        "iri_rira" => {
            const {
                &[
                    Anchor::new(172.0, 114.0, 1.0, 0.95, 0.86), // Iri / Kasitor / Eila
                    Anchor::new(194.0, 68.0, 1.0, 1.0, 0.85),   // Rall Elorim
                    Anchor::new(224.0, 108.0, 0.95, 1.2, 0.90), // Rira peninsula
                ]
            }
        }
        "reshi_isles" => {
            const {
                &[
                    Anchor::new(284.0, 62.0, 0.70, 1.35, 0.82), // Western/central Reshi Isles & Kurth
                    Anchor::new(376.0, 74.0, 0.75, 1.35, 0.84), // Eastern Reshi Isles (Arak/Sumi)
                ]
            }
        }
        "aimia" => {
            const {
                &[
                    Anchor::new(50.0, 236.0, 0.85, 0.85, 0.78), // Aimia islands
                ]
            }
        }
        _ => &[],
    }
}

/// Zones that lie across the borders of nations, or where there are none.
const LANDSCAPES: [&str; 4] = [
    "horneater_peaks",
    "misted_mountains",
    "urithiru_tower_mountains",
    "purelake",
];
/// Zones of the lands that belong to nobody.
const NOBODYS: [&str; 4] = [
    "frostlands",
    "shattered_plains",
    "unclaimed_hills",
    "urithiru_tower_mountains",
];
/// How far these reach at most, as weighted by their anchors.
const NOBODYS_M: f64 = 480_000.0;

/// The zone that a nation of the map belongs to.
fn zone_of(nation: &str) -> Option<&'static str> {
    Some(match nation {
        "Alethkar" => "alethkar",
        "Jah Keved" => "jah_keved",
        "Herdaz" => "herdaz",
        "Kharbranth" => "kharbranth",
        "Thaylenah" => "thaylenah",
        "New Natanan" => "unclaimed_hills",
        "Azir" => "azir",
        "Tashikk" | "Yezier" | "Alm" | "Desh" | "Liafor" | "Steen" => "tashikk_west_makabak",
        "Emul" | "Tukar" | "Marat" | "Greater Hexi" => "emul_tukar_marat",
        "Tu Bayla" | "Tu Fallia" | "Triax" => "tu_bayla",
        "Babatharnam" | "Marabethia" | "Yulay" => "babatharnam",
        "Iri" | "Rira" => "iri_rira",
        "Shinovar" => "shinovar",
        "Reshi Isles" => "reshi_isles",
        "Aimia" => "aimia",
        _ => return None,
    })
}

#[derive(Clone, Debug)]
struct Land {
    zone: u16,
    low: DVec2,
    high: DVec2,
    outline: Vec<DVec2>,
}

/// Whose land is where: the nations by their borders on the map, and the zones of `nation_at` between them.
#[derive(Clone, Debug, Default)]
pub struct Territories {
    lands: Vec<Land>,
}

impl Territories {
    pub fn new(nations: &[NationMeta], areas: &[Area]) -> Result<Self> {
        let of_nations = areas.iter().filter(|a| a.layer == Layer::Nations);
        let lands = of_nations.map(|a| {
            let zone = zone_of(&a.name).and_then(|z| nations.iter().find(|n| n.slug == z));
            let zone = zone.with_context(|| format!("no region has the nation '{}'", a.name))?;
            let all = |f: fn(DVec2, DVec2) -> DVec2| a.outline.iter().copied().reduce(f);
            Ok(Land {
                zone: zone.id,
                low: all(DVec2::min).unwrap_or_default(),
                high: all(DVec2::max).unwrap_or_default(),
                outline: a.outline.clone(),
            })
        });
        Ok(Self {
            lands: lands.collect::<Result<_>>()?,
        })
    }

    /// The zone of the nation that a place belongs to.
    pub fn owner(&self, p: DVec2) -> Option<u16> {
        let holds = |l: &&Land| {
            p.cmpge(l.low).all() && p.cmple(l.high).all() && {
                let ends = l.outline.iter().zip(l.outline.iter().cycle().skip(1));
                let crossed = ends.filter(|(a, b)| {
                    (a.y > p.y) != (b.y > p.y)
                        && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x
                });
                crossed.count() % 2 == 1
            }
        };
        self.lands.iter().find(holds).map(|l| l.zone)
    }

    /// Like `nation_at`, which looks at `near`, a place not far from `p`: it gives landscapes softer edges.
    pub fn zone(&self, nations: &[NationMeta], p: DVec2, near: DVec2) -> u16 {
        let zone = nation_at(nations, near);
        let is = |list: &[&str]| {
            let slug = nations.iter().find(|n| n.id == zone);
            slug.is_some_and(|n| list.contains(&n.slug.as_str()))
        };
        match self.owner(p) {
            _ if self.lands.is_empty() || is(&LANDSCAPES) => zone,
            Some(owner) => owner,
            None if zone == 0 || is(&NOBODYS) => zone,
            None => {
                let next = (nations.iter())
                    .filter(|n| NOBODYS.contains(&n.slug.as_str()))
                    .map(|n| {
                        let all = anchors_for_slug(&n.slug).iter().map(|a| a.dist(near));
                        (n.id, all.fold(f64::INFINITY, f64::min))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                next.filter(|n| n.1 < NOBODYS_M).map_or(zone, |n| n.0)
            }
        }
    }
}

/// Look up the canonical owning nation id for a world coordinate `(x, y)` in metres.
///
/// Matches land/Purelake coordinates to their canonical Roshar nation using anisotropic
/// multi-anchor territory zones, and returns `0` (`Oceans`) for deep open-ocean points far
/// from every Roshar landmass.
fn nation_at(nations: &[NationMeta], world_xy: DVec2) -> u16 {
    let mut best_id: Option<u16> = None;
    let mut best_dist = f64::INFINITY;
    let mut ocean_id = 0u16;

    for n in nations {
        if n.primary_biome == Biome::Ocean {
            ocean_id = n.id;
            continue;
        }
        let anchors = anchors_for_slug(&n.slug);
        let d = if anchors.is_empty() {
            world_xy.distance(n.center)
        } else {
            anchors
                .iter()
                .map(|a| a.dist(world_xy))
                .fold(f64::INFINITY, f64::min)
        };
        if d < best_dist {
            best_dist = d;
            best_id = Some(n.id);
        }
    }

    // If far out in open ocean (> 580 km weighted distance from every Roshar land anchor),
    // classify as Oceans.
    if best_dist > 580_000.0 {
        return ocean_id;
    }

    best_id.unwrap_or(ocean_id)
}
