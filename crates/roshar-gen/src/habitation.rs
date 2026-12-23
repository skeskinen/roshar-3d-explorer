//! Layer 3 — Human Habitation & Modification Layer.
//!
//! Operates on top of Layer 1 (Geology) and Layer 2 (Biology):
//! - Deterministically synthesizes procedural wilderness villages, hamlets,
//!   lone shepherd's huts with dry-stone chull pens, and Purelake stilt villages
//!   from macro population density.
//! - Never levels ground for roads, yards or towns: streets and plazas are painted on the natural
//!   surface and buildings stand on foundations. Only authored `[[spots.flatten]]` entries reshape it.
//! - Paints `Cobble`, `Road`, `TroddenEarth`, `Foundation`, and `Farmland`.
//! - Fells/clears natural flora inside roads, yards, warcamps, and spots.
//! - Places culturally appropriate Roshar architecture (`StormWedge`, `Dome`,
//!   `GableHouse`, `OathgateRing`, `SteppedTier`, warcamp barracks/tents/bridges,
//!   Purelake stilts, and hand-authored `SpotOverride` solids).

use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub use crate::geology::EmitArea;
use crate::hydrology::PURELAKE_WATER_Z;
use glam::{DVec2, Quat, Vec3};
use roshar_pack::{
    Biome, Ground, Material, NationMeta, SEA_LEVEL_M, Settlement, SettlementKind, Shape, Solid,
    SpotOverride, WorldPack, polygon_distance,
};

use crate::{
    city::{City, CityGround},
    geology::{GeoSample, geo_sample, sample_macro_smooth},
    land::land,
    noise::{fbm2, grad_noise2, hash2, point_segment_dist_sq, smoothstep, splitmix64, u64_to_f32},
};

/// Architectural tradition inferred from Roshar biome / nation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArchStyle {
    /// East-sloped storm-hardened stone (Alethkar, Jah Keved, Frostlands, Herdaz, Horneater, etc.).
    Vorin,
    /// Tall thin terraced apartment blocks, domed civic accents, ochre plaster & pale limestone colonnades (Azir, Emul, Tukar, Tashikk).
    Makabak,
    /// Pitched-roof timber & painted clay cottages on soil; stark bare-stone hilltop monasteries (Shinovar).
    Shin,
    /// Low rockbud-domed stone dwellings on submerged stone blocks right at water level (Purelake).
    Purelake,
    /// Tall 3-4 story golden-ochre & pale limestone stepped coastal buildings (Iri & Rira).
    Iriali,
    /// Low woven canvas & timber coastal pavilions, ledge tents, and shell-plate boardwalks (Reshi Isles).
    Reshi,
    /// Washed-out polychrome blocky crem houses with flat/terrace roofs & bell towers (Kharbranth).
    Kharbranth,
    /// Steep-roofed stone & weathered timber GableHouse merchant quarters behind ward storm-walls (Thaylenah).
    Thaylen,
}

impl ArchStyle {
    pub fn from_site(b: Biome, nation_id: u16) -> Self {
        if b == Biome::Purelake || nation_id == 10 {
            Self::Purelake
        } else if b == Biome::Shinovar || nation_id == 17 {
            Self::Shin
        } else if b == Biome::ReshiArchipelago || nation_id == 20 {
            Self::Reshi
        } else if nation_id == 19 {
            Self::Iriali
        } else if nation_id == 8 {
            Self::Kharbranth
        } else if nation_id == 9 {
            Self::Thaylen
        } else if b == Biome::MakabakSteppe || (14..=16).contains(&nation_id) {
            Self::Makabak
        } else {
            Self::Vorin
        }
    }
}

impl ArchStyle {
    /// Steepest ground across a footprint this tradition still builds on.
    fn build_grade(self) -> f32 {
        match self {
            // Terraced hillside cities.
            Self::Kharbranth => 1.00,
            Self::Thaylen => 0.60,
            _ => 0.24,
        }
    }
}

/// Short procedural dirt road or footpath belonging to a procedural settlement.
#[derive(Clone, Copy, Debug)]
pub struct ProcLane {
    pub a: DVec2,
    pub b: DVec2,
    pub half_width: f32,
}

/// Unified descriptor for both canonical `WorldPack::settlements` and
/// deterministic procedural wilderness settlements.
#[derive(Clone, Debug)]
pub struct SiteInfo {
    pub pos: DVec2,
    pub kind: SettlementKind,
    pub radius_m: f32,
    /// Natural ground level at `pos`.
    pub base_z: f32,
    pub biome: Biome,
    pub nation_id: u16,
    pub arch_tint: [f32; 3],
    pub has_oathgate: bool,
    pub seed: u32,
    pub is_canonical: bool,
    pub lanes: [Option<ProcLane>; 2],
}

/// A stretch of a `RoadSpline` near some area.
#[derive(Clone, Debug)]
pub struct RoadPart {
    /// Index into `WorldPack::roads`.
    pub road: usize,
    pub points: Vec<DVec2>,
    /// Distance along the whole road at every point.
    pub along_m: Vec<f64>,
    pub width_m: f32,
    pub paved: bool,
}

impl RoadPart {
    /// Runs of segments of this stretch that pass through the box, each with its bounds.
    fn clip(&self, min: DVec2, max: DVec2, out: &mut Vec<RoadPart>) {
        let mut open = false;
        for (i, s) in self.points.windows(2).enumerate() {
            let (lo, hi) = (s[0].min(s[1]), s[0].max(s[1]));
            if hi.x < min.x || lo.x > max.x || hi.y < min.y || lo.y > max.y {
                open = false;
                continue;
            }
            if !open {
                out.push(RoadPart {
                    road: self.road,
                    points: vec![s[0]],
                    along_m: vec![self.along_m[i]],
                    width_m: self.width_m,
                    paved: self.paved,
                });
                open = true;
            }
            let part = out.last_mut().unwrap();
            part.points.push(s[1]);
            part.along_m.push(self.along_m[i + 1]);
        }
    }
}

/// All roads cut into short stretches with bounding boxes, so that finding the ones near a point
/// does not walk every road of the continent.
pub(crate) struct RoadIndex(Vec<(DVec2, DVec2, RoadPart)>);

impl RoadIndex {
    pub(crate) fn new(world: &WorldPack) -> Self {
        const RUN: usize = 24;
        let mut runs = Vec::new();
        for (road, r) in world.roads.iter().enumerate() {
            let mut along_m = vec![0.0];
            for s in r.points.windows(2) {
                along_m.push(along_m.last().unwrap() + s[0].distance(s[1]));
            }
            // Between the gates of a mapped city its streets take over.
            let in_city = |p: DVec2| {
                (world.cities.iter())
                    .any(|c| polygon_distance(&c.wall, (p - c.center).as_vec2()) < 3.0)
            };
            let street = |i: usize| in_city(r.points[i]) && in_city(r.points[i + 1]);
            let mut i = 0;
            while i + 1 < r.points.len() {
                if street(i) {
                    i += 1;
                    continue;
                }
                let end = (i + RUN).min(r.points.len() - 1);
                let j = (i + 1..end).find(|&j| street(j)).unwrap_or(end);
                let points = r.points[i..=j].to_vec();
                let lo = points.iter().copied().reduce(DVec2::min).unwrap();
                let hi = points.iter().copied().reduce(DVec2::max).unwrap();
                let along_m = along_m[i..=j].to_vec();
                let part = RoadPart {
                    road,
                    points,
                    along_m,
                    width_m: r.width_m,
                    paved: r.paved,
                };
                runs.push((lo, hi, part));
                i = j;
            }
        }
        Self(runs)
    }

    fn near(&self, min: DVec2, max: DVec2) -> Vec<RoadPart> {
        let mut out = Vec::new();
        for (lo, hi, part) in &self.0 {
            let pad = DVec2::splat(part.width_m as f64 + 24.0);
            let (min, max) = (min - pad, max + pad);
            if hi.x >= min.x && lo.x <= max.x && hi.y >= min.y && lo.y <= max.y {
                part.clip(min, max, &mut out);
            }
        }
        out
    }
}

/// Pre-filtered habitation context covering a world bounding box (one `ZonePack` or a single point).
pub struct ZoneHabContext<'a> {
    world: &'a WorldPack,
    pub spots: Vec<&'a SpotOverride>,
    /// The stretches of road near the bounds.
    pub roads: Vec<RoadPart>,
    pub sites: Vec<SiteInfo>,
}

/// Output of Layer 3 terrain & ground modification at a single world coordinate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HabMod {
    pub height: f32,
    pub ground: Ground,
    /// Hydrological wetness (`0..1`).
    pub wetness: f32,
    /// Continuous signed shore distance in metres (`+` water, `0.0` exact shoreline, `-` dry land).
    pub shore_sdf_m: f32,
    /// True downstream rapids intensity (`0..1`, `0` on calm water).
    pub water_flow: f32,
    /// True where natural flora must be felled/cleared (roads, plazas, yards, warcamps, spots).
    pub cleared: bool,
}

/// Deterministic stone storm-capture water cistern `(world_center, radius_m)` for Vorin/Makabak
/// villages, hamlets, and shepherd's huts.
#[inline]
fn cistern_spec(site: &SiteInfo) -> Option<(DVec2, f32)> {
    let style = ArchStyle::from_site(site.biome, site.nation_id);
    if matches!(
        style,
        ArchStyle::Shin | ArchStyle::Purelake | ArchStyle::Reshi
    ) || matches!(
        site.biome,
        Biome::HorneaterPeaks | Biome::AimianRuins | Biome::NightwatcherValley
    ) {
        return None;
    }
    match site.kind {
        SettlementKind::Village => Some((
            site.pos + DVec2::new(site.radius_m as f64 * 0.32, -14.0),
            7.5,
        )),
        SettlementKind::Hamlet => Some((
            site.pos + DVec2::new(site.radius_m as f64 * 0.34, -10.0),
            5.5,
        )),
        SettlementKind::ShepherdHut => Some((site.pos + DVec2::new(4.2, 6.2), 2.8)),
        _ => None,
    }
}

/// Procedural wilderness grid cell sizes (metres).
const VILLAGE_CELL_M: f64 = 4_096.0;
const TERRACE_RADIUS: f32 = 3.85;

// Keep the widest outer farm strip in bounds, even if the town centre
// is several tiles away. Lanes and hut yards also need a fixed margin.
fn site_reach_m(radius: f32) -> f64 {
    f64::from(radius * TERRACE_RADIUS).max(f64::from(radius) + 400.0)
}
const HUT_CELL_M: f64 = 1_024.0;
const STILT_CELL_M: f64 = 1_536.0;

/// Canonical hero-city centers used for bespoke geomorphology-preserving habitation masks.
const YEDDAW_CENTER: DVec2 = DVec2::new(1_765_376.0, 1_044_480.0);
const RATHALAS_CENTER: DVec2 = DVec2::new(4_138_000.0, 1_272_000.0);
const KASITOR_CENTER: DVec2 = DVec2::new(1_272_050.0, 2_383_500.0);
const NARAK_CENTER: DVec2 = DVec2::new(4_501_504.0, 937_984.0);
const SHALLOW_CRYPTS_CENTER: DVec2 = DVec2::new(4_388_550.0, 443_600.0);

/// Returns true when `xy` falls inside Kasitor's carved NW Cusicesh harbor bay
/// (seaward of the `d_nw = 243 m` stone quay bulkhead within `1,450 m` of Kasitor).
#[inline]
fn in_kasitor_nw_bay(xy: DVec2) -> bool {
    let local = xy - KASITOR_CENTER;
    if local.length_squared() > 1_450.0 * 1_450.0 {
        return false;
    }
    let nw_proj =
        local.x * -std::f64::consts::FRAC_1_SQRT_2 + local.y * std::f64::consts::FRAC_1_SQRT_2;
    nw_proj > 245.0
}

impl<'a> ZoneHabContext<'a> {
    /// Gather all canonical features + deterministic wilderness settlements whose
    /// influence (including farmland halos and lanes) can overlap `[min_xy, max_xy]`.
    pub fn for_bounds(
        world: &'a WorldPack,
        min_xy: DVec2,
        max_xy: DVec2,
        include_wilderness: bool,
    ) -> Self {
        Self::gather(world, min_xy, max_xy, include_wilderness)
    }

    /// Context for object placement in `[min_xy, max_xy]`. Bounds should include a margin (see
    /// `emit_habitation_solids`).
    pub fn for_objects(world: &'a WorldPack, min_xy: DVec2, max_xy: DVec2) -> Self {
        Self::gather(world, min_xy, max_xy, true)
    }

    /// The part of this context that can affect points inside `[min_xy, max_xy]`.
    pub fn narrowed(&self, min_xy: DVec2, max_xy: DVec2) -> Self {
        let near = |p: DVec2, r: f64| {
            p.x + r >= min_xy.x && p.x - r <= max_xy.x && p.y + r >= min_xy.y && p.y - r <= max_xy.y
        };
        Self {
            world: self.world,
            spots: self
                .spots
                .iter()
                .copied()
                .filter(|s| near(s.center, spot_reach_m(s)))
                .collect(),
            roads: {
                let mut out = Vec::new();
                for r in &self.roads {
                    let pad = DVec2::splat(r.width_m as f64 + 24.0);
                    r.clip(min_xy - pad, max_xy + pad, &mut out);
                }
                out
            },
            sites: self
                .sites
                .iter()
                .filter(|s| near(s.pos, site_reach_m(s.radius_m)))
                .cloned()
                .collect(),
        }
    }

    fn gather(
        world: &'a WorldPack,
        min_xy: DVec2,
        max_xy: DVec2,
        include_wilderness: bool,
    ) -> Self {
        // 1. Overlapping SpotOverrides.
        let spots: Vec<&SpotOverride> = world
            .all_spots()
            .filter(|sp| {
                let r = spot_reach_m(sp);
                sp.center.x + r >= min_xy.x
                    && sp.center.x - r <= max_xy.x
                    && sp.center.y + r >= min_xy.y
                    && sp.center.y - r <= max_xy.y
            })
            .collect();

        // 2. Overlapping macro roads.
        let roads = land(world).roads.near(min_xy, max_xy);

        // 3. Overlapping canonical settlements (including outer terraced farmland halo).
        let mut sites = Vec::new();
        for s in &world.settlements {
            let halo = site_reach_m(s.kind.radius_m());
            if s.pos.x + halo >= min_xy.x
                && s.pos.x - halo <= max_xy.x
                && s.pos.y + halo >= min_xy.y
                && s.pos.y - halo <= max_xy.y
            {
                sites.push(canonical_to_site(world, s));
            }
        }

        if include_wilderness {
            // 4. Tier A: Procedural Villages & Hamlets on a 4,096 m world hash grid.
            let v_pad = site_reach_m(SettlementKind::Village.radius_m());
            let vx0 = ((min_xy.x - v_pad) / VILLAGE_CELL_M).floor() as i64;
            let vy0 = ((min_xy.y - v_pad) / VILLAGE_CELL_M).floor() as i64;
            let vx1 = ((max_xy.x + v_pad) / VILLAGE_CELL_M).floor() as i64;
            let vy1 = ((max_xy.y + v_pad) / VILLAGE_CELL_M).floor() as i64;

            for cy in vy0..=vy1 {
                for cx in vx0..=vx1 {
                    if let Some(site) = eval_proc_village(world, cx, cy, &world.settlements) {
                        let halo = site_reach_m(site.radius_m);
                        if site.pos.x + halo >= min_xy.x
                            && site.pos.x - halo <= max_xy.x
                            && site.pos.y + halo >= min_xy.y
                            && site.pos.y - halo <= max_xy.y
                        {
                            sites.push(site);
                        }
                    }
                }
            }

            // 5. Tier B: Procedural Shepherd's Huts on a 1,024 m world hash grid.
            let h_pad = 165.0;
            let hx0 = ((min_xy.x - h_pad) / HUT_CELL_M).floor() as i64;
            let hy0 = ((min_xy.y - h_pad) / HUT_CELL_M).floor() as i64;
            let hx1 = ((max_xy.x + h_pad) / HUT_CELL_M).floor() as i64;
            let hy1 = ((max_xy.y + h_pad) / HUT_CELL_M).floor() as i64;

            let existing_major_count = sites.len();
            for cy in hy0..=hy1 {
                for cx in hx0..=hx1 {
                    if let Some(site) = eval_proc_hut(world, cx, cy, &sites[..existing_major_count])
                    {
                        let halo = site.radius_m as f64 + 110.0;
                        if site.pos.x + halo >= min_xy.x
                            && site.pos.x - halo <= max_xy.x
                            && site.pos.y + halo >= min_xy.y
                            && site.pos.y - halo <= max_xy.y
                        {
                            sites.push(site);
                        }
                    }
                }
            }

            // 6. Unkalaki villages on the warm shores of volcanic craters.
            for c in land(world).calderas_in(min_xy - 60.0, max_xy + 60.0) {
                if let Some(site) = eval_caldera_village(world, &c, &sites) {
                    let halo = site.radius_m as f64 + 140.0;
                    if site.pos.x + halo >= min_xy.x
                        && site.pos.x - halo <= max_xy.x
                        && site.pos.y + halo >= min_xy.y
                        && site.pos.y - halo <= max_xy.y
                    {
                        sites.push(site);
                    }
                }
            }
        }

        Self {
            world,
            spots,
            roads,
            sites,
        }
    }
}

/// Deterministically locate the nearest procedural wilderness shepherd's hut
/// within `search_radius_m` of `near_xy`, returning `(world_xy, ground_z)`.
pub fn find_nearest_shepherd_hut(
    world: &WorldPack,
    near_xy: DVec2,
    search_radius_m: f64,
) -> Option<(DVec2, f32)> {
    let min_xy = near_xy - DVec2::splat(search_radius_m);
    let max_xy = near_xy + DVec2::splat(search_radius_m);
    let ctx = ZoneHabContext::for_bounds(world, min_xy, max_xy, true);
    ctx.sites
        .iter()
        .filter(|s| s.kind == SettlementKind::ShepherdHut)
        .min_by(|a, b| {
            a.pos
                .distance_squared(near_xy)
                .total_cmp(&b.pos.distance_squared(near_xy))
        })
        .map(|s| (s.pos, s.base_z))
}

fn nation_tint(world: &WorldPack, nation_id: u16) -> [f32; 3] {
    world
        .nations
        .iter()
        .find(|n| n.id == nation_id)
        .map(|n: &NationMeta| n.arch_tint)
        .unwrap_or([0.92, 0.90, 0.86])
}

/// Distance from its centre at which an authored spot can still change anything.
fn spot_reach_m(sp: &SpotOverride) -> f64 {
    let flat = sp
        .flatten
        .iter()
        .map(|f| f.center.length() + f.reach_m())
        .fold(0.0, f32::max);
    (sp.radius_m + 60.0).max(sp.radius_m * 1.04).max(flat + 1.0) as f64
}

/// Nobody settles the Shattered Plains: only authored places stand in chasm country.
fn in_chasm_country(world: &WorldPack, p: DVec2) -> bool {
    land(world)
        .base()
        .is_some_and(|b| b.chasms.inside(p) > 0.004)
}

/// Slope across a footprint of about 80 m, the scale that decides whether a hamlet can stand here.
fn site_slope(world: &WorldPack, p: DVec2) -> f32 {
    land(world).base().map_or(0.0, |b| b.sample(p, 40.0).slope)
}

/// The city built after a map at the site of a settlement.
fn planned_city(world: &WorldPack, site: DVec2) -> Option<&City> {
    land(world).cities.iter().find(|c| c.plan.center == site)
}

fn canonical_to_site(world: &WorldPack, s: &Settlement) -> SiteInfo {
    let geo = geo_sample(world, s.pos);
    let tint = nation_tint(world, s.region_id);
    let radius_m = planned_city(world, s.pos).map_or(s.kind.radius_m(), |c| c.radius_m);
    SiteInfo {
        pos: s.pos,
        kind: s.kind,
        radius_m,
        base_z: geo.height,
        biome: geo.biome,
        nation_id: s.region_id,
        arch_tint: tint,
        has_oathgate: s.has_oathgate,
        seed: s.seed,
        is_canonical: true,
        lanes: [None, None],
    }
}

fn eval_proc_village(
    world: &WorldPack,
    cx: i64,
    cy: i64,
    canonical: &[Settlement],
) -> Option<SiteInfo> {
    let h = hash2(world.seed ^ 0xA1E7_4001, cx, cy);
    let roll = u64_to_f32(h);
    let h2 = splitmix64(h);
    let h3 = splitmix64(h2);

    let cell_min = DVec2::new(cx as f64, cy as f64) * VILLAGE_CELL_M + 420.0;
    let cell_max = cell_min + (VILLAGE_CELL_M - 840.0);

    let mut pos = DVec2::new(
        (cx as f64 + 0.18 + 0.64 * u64_to_f32(h2) as f64) * VILLAGE_CELL_M,
        (cy as f64 + 0.18 + 0.64 * u64_to_f32(h3) as f64) * VILLAGE_CELL_M,
    );

    // Quick macro reject before full geo evaluation.
    let m = sample_macro_smooth(world, pos);
    if m.pop < 0.14 || m.purelake_w > 0.35 || m.ocean_w > 0.45 {
        return None;
    }

    // Spawn probability scales directly with population density.
    let spawn_p = ((m.pop - 0.12) * 1.15).clamp(0.06, 0.68);
    if roll > spawn_p {
        return None;
    }

    // Settle where a storm-wary people would: on gentle ground, out of the wind, near water but not
    // in it.
    if let Some(base) = land(world).base() {
        let mut best = f32::INFINITY;
        let start = pos;
        for k in 0..13usize {
            let ring = [0.0, 420.0, 900.0][k.div_ceil(6)];
            let ang = k as f64 * std::f64::consts::FRAC_PI_3 + if k > 6 { 0.5 } else { 0.0 };
            let p = (start + DVec2::from_angle(ang) * ring).clamp(cell_min, cell_max);
            let t = base.sample(p, 80.0);
            if t.height < 6.0 || t.chasm > 0.05 || t.river_m < t.river_width * 0.5 + 45.0 {
                continue;
            }
            let near_water = if t.river_m < 420.0 { 0.35 } else { 0.0 };
            let score = t.slope * 14.0 - t.lait * 0.9 - t.lee * 0.25 - near_water + k as f32 * 0.03;
            if score < best {
                (best, pos) = (score, p);
            }
        }
        if best == f32::INFINITY || site_slope(world, pos) > 0.17 {
            return None;
        }
    }

    if in_chasm_country(world, pos) {
        return None;
    }

    // Do not crowd canonical settlements.
    for cs in canonical {
        let min_sep = cs.kind.radius_m() as f64 + 1_300.0;
        if cs.pos.distance_squared(pos) < min_sep * min_sep {
            return None;
        }
    }

    let geo = geo_sample(world, pos);
    let geo_max_elev = if geo.geothermal > 0.20 {
        2_350.0
    } else {
        1_950.0
    };
    if geo.is_water || geo.chasm > 0.08 || geo.height < 5.0 || geo.height > geo_max_elev {
        return None;
    }
    if matches!(
        geo.biome,
        Biome::Ocean
            | Biome::Purelake
            | Biome::TowerMountains
            | Biome::MistedMountains
            | Biome::AimianRuins
            | Biome::NightwatcherValley
    ) {
        return None;
    }

    let h4 = splitmix64(h3);
    let is_village = m.pop > 0.34 && u64_to_f32(h4) < 0.52;
    let kind = if is_village {
        SettlementKind::Village
    } else {
        SettlementKind::Hamlet
    };
    let radius_m = if is_village {
        195.0 + 75.0 * u64_to_f32(splitmix64(h4))
    } else {
        105.0 + 45.0 * u64_to_f32(splitmix64(h4))
    };

    // Synthesize 2 local dirt approach lanes radiating gently from the village center.
    let ang0 = u64_to_f32(h4) * TAU;
    let ang1 = ang0 + PI * (0.72 + 0.56 * u64_to_f32(splitmix64(h4 ^ 0x11)));
    let len0 = radius_m as f64 * 1.85;
    let len1 = radius_m as f64 * 1.55;
    let lane0 = ProcLane {
        a: pos - DVec2::new(ang0.cos() as f64, ang0.sin() as f64) * (radius_m as f64 * 0.4),
        b: pos + DVec2::new(ang0.cos() as f64, ang0.sin() as f64) * len0,
        half_width: 3.2,
    };
    let lane1 = ProcLane {
        a: pos,
        b: pos + DVec2::new(ang1.cos() as f64, ang1.sin() as f64) * len1,
        half_width: 2.6,
    };

    Some(SiteInfo {
        pos,
        kind,
        radius_m,
        base_z: geo.height,
        biome: geo.biome,
        nation_id: geo.nation_id,
        arch_tint: nation_tint(world, geo.nation_id),
        has_oathgate: false,
        seed: (h & 0xFFFF_FFFF) as u32,
        is_canonical: false,
        lanes: [Some(lane0), Some(lane1)],
    })
}

fn eval_proc_hut(
    world: &WorldPack,
    cx: i64,
    cy: i64,
    major_sites: &[SiteInfo],
) -> Option<SiteInfo> {
    let h = hash2(world.seed ^ 0x54E9_1001, cx, cy);
    let roll = u64_to_f32(h);
    let h2 = splitmix64(h);
    let h3 = splitmix64(h2);

    let pos = DVec2::new(
        (cx as f64 + 0.16 + 0.68 * u64_to_f32(h2) as f64) * HUT_CELL_M,
        (cy as f64 + 0.16 + 0.68 * u64_to_f32(h3) as f64) * HUT_CELL_M,
    );

    let m = sample_macro_smooth(world, pos);
    if m.pop < 0.02 || m.purelake_w > 0.35 || m.ocean_w > 0.45 {
        return None;
    }

    // Shepherd's huts appear even in sparse Frostlands & highlands (~18%),
    // scaling up to ~44% in richer countryside (and slightly higher in pastoral Tu Bayla)!
    let mut spawn_p = (0.16 + m.pop * 0.42).clamp(0.14, 0.46);
    if m.nation_id == 12 && m.macro_h < 420.0 {
        spawn_p = (spawn_p * 1.25).min(0.56);
    }
    if roll > spawn_p {
        return None;
    }

    if in_chasm_country(world, pos) {
        return None;
    }

    // Keep clear of major settlements and villages.
    for ms in major_sites {
        let min_sep = ms.radius_m as f64 + 220.0;
        if ms.pos.distance_squared(pos) < min_sep * min_sep {
            return None;
        }
    }

    let geo = geo_sample(world, pos);
    let geo_max_elev = if geo.geothermal > 0.20 {
        2_350.0
    } else {
        2_150.0
    };
    if geo.is_water || geo.chasm > 0.05 || geo.height < 4.0 || geo.height > geo_max_elev {
        return None;
    }
    if matches!(
        geo.biome,
        Biome::Ocean | Biome::Purelake | Biome::AimianRuins | Biome::NightwatcherValley
    ) {
        return None;
    }

    // A yard with pens needs moderately level ground.
    if geo.slope > 0.24 || site_slope(world, pos) > 0.21 || geo.wetness > 0.85 {
        return None;
    }

    // Short footpath heading west/south-west out of the sheltered yard!
    let h4 = splitmix64(h3);
    let ang = PI * (0.70 + 0.60 * u64_to_f32(h4));
    let lane = ProcLane {
        a: pos + DVec2::new(-5.0, 0.0),
        b: pos + DVec2::new(ang.cos() as f64, ang.sin() as f64) * 78.0,
        half_width: 1.8,
    };

    Some(SiteInfo {
        pos,
        kind: SettlementKind::ShepherdHut,
        radius_m: 34.0,
        base_z: geo.height,
        biome: geo.biome,
        nation_id: geo.nation_id,
        arch_tint: nation_tint(world, geo.nation_id),
        has_oathgate: false,
        seed: (h & 0xFFFF_FFFF) as u32,
        is_canonical: false,
        lanes: [Some(lane), None],
    })
}

/// World-space positions and appearance seeds, independent of the requesting object cell.
fn stilt_plots(site: &SiteInfo) -> impl Iterator<Item = (DVec2, u64, u64)> {
    let count = if site.is_canonical { 14 } else { 9 };
    (0..count).map(move |i| {
        let h = splitmix64((site.seed as u64) ^ (i as u64).wrapping_mul(0x517C_C1B7_2722_0A95));
        let h2 = splitmix64(h);
        let ang = (i as f64 / count as f64) * TAU as f64 + (u64_to_f32(h) as f64 - 0.5) * 0.32;
        let dist = if i == 0 {
            0.0
        } else {
            20.0 + (site.radius_m as f64 * 0.58 - 20.0) * (0.20 + 0.80 * u64_to_f32(h2) as f64)
        };
        let wp = site.pos + DVec2::new(ang.cos() * dist, ang.sin() * dist);
        (wp, h, h2)
    })
}

fn eval_proc_stilt_village(
    world: &WorldPack,
    cx: i64,
    cy: i64,
    canonical: &[Settlement],
) -> Option<SiteInfo> {
    let h = hash2(world.seed ^ 0x901E_1A8E, cx, cy);
    let roll = u64_to_f32(h);
    if roll > 0.30 {
        return None;
    }
    let h2 = splitmix64(h);
    let h3 = splitmix64(h2);
    let pos = DVec2::new(
        (cx as f64 + 0.2 + 0.6 * u64_to_f32(h2) as f64) * STILT_CELL_M,
        (cy as f64 + 0.2 + 0.6 * u64_to_f32(h3) as f64) * STILT_CELL_M,
    );
    let m = sample_macro_smooth(world, pos);
    if m.purelake_w < 0.72 {
        return None;
    }
    for cs in canonical {
        if cs.pos.distance_squared(pos) < 550.0 * 550.0 {
            return None;
        }
    }
    // Macro lake cover extends over some dry capes. Leave enough open
    // water for the outermost platform as well as the centre of the hamlet.
    let g = geo_sample(world, pos);
    if g.ground != Ground::PurelakeWater || g.shore_m > -165.0 || g.height != PURELAKE_WATER_Z {
        return None;
    }
    let site = SiteInfo {
        pos,
        kind: SettlementKind::PurelakeStiltVillage,
        radius_m: 165.0,
        base_z: PURELAKE_WATER_Z,
        biome: Biome::Purelake,
        nation_id: 10,
        arch_tint: [0.84, 0.82, 0.76],
        has_oathgate: false,
        seed: (h & 0xFFFF_FFFF) as u32,
        is_canonical: false,
        lanes: [None, None],
    };
    // Small rocky islets also occur well away from the mapped shore.
    // Test the footprint of every house, including the inn at the centre.
    let mut previous: Option<DVec2> = None;
    for (p, _, _) in stilt_plots(&site) {
        if previous.is_some_and(|q| p.distance_squared(q) < 20.0 * 20.0) {
            return None;
        }
        previous = Some(p);
        for offset in [DVec2::ZERO, DVec2::X, -DVec2::X, DVec2::Y, -DVec2::Y] {
            if crate::sample_height(world, p + 10.0 * offset) != PURELAKE_WATER_Z {
                return None;
            }
        }
    }
    Some(site)
}

/// Unkalaki village on the warm shore bench of a volcanic crater, above the height where people
/// settle elsewhere.
fn eval_caldera_village(
    world: &WorldPack,
    crater: &crate::land::Caldera,
    existing_sites: &[SiteInfo],
) -> Option<SiteInfo> {
    let (center, radius) = (crater.center, crater.radius_m as f64);
    let h5 = crater.seed;
    if !crater.has_village() {
        return None;
    }

    // Probe warm shore-bench candidate azimuths favoring sheltered western/NW/SW benches!
    let cand_angs = [-2.55_f64, 2.65, -1.95, 2.05, 3.05, -0.75];
    let mut chosen: Option<(DVec2, GeoSample)> = None;
    for ang in cand_angs {
        let dir = DVec2::new(ang.cos(), ang.sin());
        for &r_frac in &[0.55_f64, 0.61, 0.50] {
            let spot = center + dir * (radius * r_frac);
            let g = geo_sample(world, spot);
            if g.is_water
                || g.ground == Ground::PurelakeWater
                || g.wetness >= 0.72
                || g.geothermal < 0.22
            {
                continue;
            }
            // Verify spot sits safely dry outside the pool water margin!
            let toward_pool = spot - dir * 14.0;
            let g_in = geo_sample(world, toward_pool);
            if g_in.is_water {
                continue;
            }
            chosen = Some((spot, g));
            break;
        }
        if chosen.is_some() {
            break;
        }
    }

    let (pos, geo) = chosen?;
    for es in existing_sites {
        let min_sep = if es.is_canonical {
            es.radius_m as f64 + 260.0
        } else {
            160.0
        };
        if es.pos.distance_squared(pos) < min_sep * min_sep {
            return None;
        }
    }

    let village_r = 46.0 + 14.0 * u64_to_f32(splitmix64(h5));
    // Gentle footpath curving along the caldera shore rim.
    let to_center = (center - pos).normalize_or_zero();
    let tang = DVec2::new(-to_center.y, to_center.x);
    let lane = ProcLane {
        a: pos - tang * 32.0,
        b: pos + tang * 46.0,
        half_width: 2.0,
    };

    Some(SiteInfo {
        pos,
        kind: SettlementKind::Hamlet,
        radius_m: village_r,
        base_z: geo.height,
        biome: Biome::HorneaterPeaks,
        nation_id: 6,
        arch_tint: nation_tint(world, 6),
        has_oathgate: false,
        seed: (h5 & 0xFFFF_FFFF) as u32,
        is_canonical: false,
        lanes: [Some(lane), None],
    })
}

/// Fields, yards and streets keep to slopes gentler than these.
const FARM_SLOPE: f32 = 0.13;
const PAVED_SLOPE: f32 = 0.20;

/// Apply Layer 3 ground cover painting, flora clearing and authored `flatten` entries at `xy`.
/// Apart from those entries the height is the natural one.
pub fn apply_habitation_mod(xy: DVec2, geo: &GeoSample, ctx: &ZoneHabContext<'_>) -> HabMod {
    let mut ground = geo.ground;
    let mut wetness = geo.wetness;
    let mut shore_sdf_m = geo.shore_sdf_m;
    let mut water_flow = geo.water_flow;
    let mut cleared = false;

    // 1. Farmland halos on gentle ground, larger on river floodplains and in laits.
    if !geo.is_water
        && geo.chasm < 0.08
        && geo.height > 4.0
        && geo.height < 1350.0
        && geo.slope < FARM_SLOPE
        && !matches!(
            geo.biome,
            Biome::ShatteredPlains
                | Biome::StormBarrens
                | Biome::Frostlands
                | Biome::TowerMountains
                | Biome::MistedMountains
                | Biome::HorneaterPeaks
                | Biome::Purelake
                | Biome::Ocean
                | Biome::AimianRuins
                | Biome::NightwatcherValley
        )
        && ground != Ground::Snow
    {
        let breadbasket = geo.nation_id == 11 || geo.nation_id == 12;
        let fertile_terrace =
            geo.floodplain > if breadbasket { 0.10 } else { 0.18 } || geo.lait_shelter > 0.22;
        for site in &ctx.sites {
            if matches!(site.biome, Biome::AimianRuins | Biome::NightwatcherValley) {
                continue;
            }
            let (inner, outer) = match site.kind {
                SettlementKind::Capital
                | SettlementKind::City
                | SettlementKind::Town
                | SettlementKind::Village
                | SettlementKind::Hamlet => (
                    site.radius_m * 0.94,
                    if fertile_terrace {
                        site.radius_m * if breadbasket { TERRACE_RADIUS } else { 3.05 }
                    } else {
                        site.radius_m * 2.15
                    },
                ),
                SettlementKind::ShepherdHut if fertile_terrace => (30.0, 125.0),
                _ => continue,
            };
            // Fields come up to the walls of a mapped city, whatever their course.
            let inner = match planned_city(ctx.world, site.pos) {
                Some(city) if !city.plan.style.farms => continue,
                Some(_) => site.radius_m * 0.4,
                None => inner,
            };
            let d = xy.distance(site.pos) as f32;
            if d > inner && d < outer {
                if fertile_terrace && geo.wetness < 0.88 {
                    // Ordered lavis strips along river floodplains and sheltered laits!
                    let strip_x = (xy.x / 36.0).floor() as i64;
                    let strip_y = (xy.y / 64.0).floor() as i64;
                    let ux = (xy.x / 36.0 - strip_x as f64) as f32;
                    let uy = (xy.y / 64.0 - strip_y as f64) as f32;
                    let plot_h = hash2(site.seed as u64 ^ 0xFA41_7E44, strip_x, strip_y);
                    let falloff = 1.0 - smoothstep(inner, outer, d);
                    if u64_to_f32(plot_h) < 0.52 + 0.42 * falloff
                        && ux > 0.08
                        && ux < 0.92
                        && uy > 0.07
                        && uy < 0.93
                    {
                        ground = Ground::Farmland;
                        break;
                    }
                } else if !matches!(site.kind, SettlementKind::ShepherdHut) {
                    // Standard checkered field plots (~88 m squares) with narrow hedgerow borders.
                    let fx = (xy.x / 88.0).floor() as i64;
                    let fy = (xy.y / 88.0).floor() as i64;
                    let ux = (xy.x / 88.0 - fx as f64) as f32;
                    let uy = (xy.y / 88.0 - fy as f64) as f32;
                    let plot_h = hash2(site.seed as u64 ^ 0xFA41_0001, fx, fy);
                    let falloff = 1.0 - smoothstep(inner, outer, d);
                    if u64_to_f32(plot_h) < 0.35 + 0.55 * falloff
                        && ux > 0.06
                        && ux < 0.94
                        && uy > 0.06
                        && uy < 0.94
                    {
                        ground = Ground::Farmland;
                        break;
                    }
                }
            }
        }
    }

    // 2. Macro roads & procedural lanes, painted on the land as it lies.
    //    Nightwatcher's Valley is strictly wild & untouched (ZERO interior roads).
    //    Shinovar obeys the Sacred Stone vs. Soil taboo: roads are ALWAYS `Ground::Road` (packed earth/timber), NEVER `Ground::Cobble`!
    if !geo.is_water && geo.chasm < 0.35 && geo.biome != Biome::NightwatcherValley {
        let is_shin = geo.biome == Biome::Shinovar;
        for rd in &ctx.roads {
            let half_w = (rd.width_m * 0.5).max(2.5);
            let clear_w = half_w + 4.5;
            let clear_w2 = (clear_w as f64) * (clear_w as f64);
            let mut min_d2 = f64::MAX;
            for seg in rd.points.windows(2) {
                let (d2, _) = point_segment_dist_sq(xy, seg[0], seg[1]);
                if d2 < min_d2 {
                    min_d2 = d2;
                }
            }
            if min_d2 < clear_w2 {
                let d = min_d2.sqrt() as f32;
                cleared = true;
                if d <= half_w {
                    ground = if rd.paved && !is_shin {
                        Ground::Cobble
                    } else {
                        Ground::Road
                    };
                } else if d <= half_w + 1.8 && ground != Ground::Cobble {
                    ground = Ground::Road;
                }
            }
        }

        // Procedural village lanes & organically winding shepherd footpaths.
        for site in &ctx.sites {
            for lane in site.lanes.iter().flatten() {
                let pad_w = lane.half_width + 4.4;
                let (d2, _) = point_segment_dist_sq(xy, lane.a, lane.b);
                if d2 < (pad_w as f64) * (pad_w as f64) {
                    let meander = grad_noise2(site.seed as u64 ^ 0x1A4E_0001, xy * (1.0 / 22.0))
                        * 1.4
                        + grad_noise2(site.seed as u64 ^ 0x1A4E_0002, xy * (1.0 / 7.5)) * 0.45;
                    let raw_d = d2.sqrt() as f32;
                    let d = (raw_d + meander * 0.65).max(0.0);
                    let clear_w = lane.half_width + 2.0;
                    if d < clear_w {
                        let edge_patch =
                            grad_noise2(site.seed as u64 ^ 0x1A4E_0003, xy * (1.0 / 4.0));
                        if d <= lane.half_width + edge_patch * 0.45 {
                            cleared = true;
                            if ground != Ground::Cobble || is_shin {
                                ground = Ground::Road;
                            }
                        } else if d < clear_w * 0.85 {
                            cleared = true;
                        }
                    }
                }
            }
        }
    }

    // 3. Settlements (Canonical & Procedural): paint plazas/yards on the natural surface, clear flora.
    for site in &ctx.sites {
        if site.kind == SettlementKind::PurelakeStiltVillage
            || matches!(site.biome, Biome::NightwatcherValley | Biome::AimianRuins)
            || geo.biome == Biome::NightwatcherValley
        {
            continue;
        }

        if let Some(city) = planned_city(ctx.world, site.pos) {
            let to = (xy - site.pos).as_vec2();
            for (outline, kind) in &city.plan.grounds {
                if !geo.is_water && polygon_distance(outline, to) < 0.0 {
                    (cleared, ground) = (true, *kind);
                }
            }
            let at = city.ground(ctx.world, xy);
            cleared |= !matches!(at, CityGround::Outside | CityGround::Park);
            if !geo.is_water && !geo.ground.is_water() {
                ground = match at {
                    CityGround::Street => Ground::Cobble,
                    CityGround::Yard => Ground::TroddenEarth,
                    CityGround::Glacis if ground != Ground::Cobble => Ground::TroddenEarth,
                    CityGround::Park => geo.ground,
                    _ => ground,
                };
            }
            continue;
        }

        // Quick bounding reject before evaluating organic multi-octave yard warps.
        let max_check_r = match site.kind {
            SettlementKind::Monastery => 96.0,
            SettlementKind::ShepherdHut => 40.0,
            SettlementKind::Hamlet | SettlementKind::Village => site.radius_m * 1.38,
            _ => site.radius_m * 1.12,
        };
        let raw_d = xy.distance(site.pos) as f32;
        if raw_d > max_check_r {
            continue;
        }
        // Don't fill in deep Shattered Plains chasms or paint Cobble on ChasmRock / low water / wet shores.
        if geo.chasm > 0.25 || geo.ground == Ground::ChasmRock || geo.slope > PAVED_SLOPE {
            continue;
        }
        if geo.is_water || geo.ground.is_water() || geo.height < 2.2 {
            continue;
        }
        // Preserve bespoke hero geomorphology & cover:
        // - Yeddaw: keep Shardblade-carved spiral trenches & plain-top Farmland (no Cobble plain paving!)
        // - Rathalas: keep rugged -85 m V-shaped canyon walls & Sea of Spears mouth (no Cobble walls!)
        // - Kasitor: keep NW harbor bay completely free of Cobble!
        if site.pos.distance_squared(YEDDAW_CENTER) < 5_000.0 * 5_000.0 && raw_d < 1_750.0 {
            continue;
        }
        if site.pos.distance_squared(RATHALAS_CENTER) < 5_000.0 * 5_000.0 && raw_d < 950.0 {
            continue;
        }
        if in_kasitor_nw_bay(xy) {
            continue;
        }

        // Wet riverbanks stay natural.
        let bank_fade = if matches!(
            site.kind,
            SettlementKind::Village | SettlementKind::Hamlet | SettlementKind::ShepherdHut
        ) {
            1.0 - smoothstep(0.76, 0.95, geo.wetness)
        } else {
            1.0
        };
        if bank_fade <= 0.01 {
            continue;
        }

        // Handle ShepherdHut & Hamlet/Village with organic multi-octave warped yards and
        // rocky/shrub perimeter borders so clearings blend seamlessly into Roshar wilderness!
        if site.kind == SettlementKind::ShepherdHut {
            let s_seed = site.seed as u64 ^ 0x54E9_9999;
            // Center yard organically around both hut (0,0) and chull pen (-3.5, -11.5).
            let rel = xy - (site.pos + DVec2::new(-1.2, -4.5));
            let aniso_d = ((rel.x * 1.06).powi(2) + (rel.y * 0.86).powi(2)).sqrt() as f32;

            // 3-octave organic yard warp (24 m, 10 m, 4.2 m) + rocky edge grain.
            let yard_n = fbm2(s_seed, xy * (1.0 / 24.0), 3, 2.35, 0.52);
            let edge_n = grad_noise2(s_seed ^ 0x1337, xy * (1.0 / 5.5));
            let eff_radius = (21.5 + yard_n * 7.2 + edge_n * 2.4).clamp(13.5, 31.0);
            let norm = aniso_d / eff_radius;

            // Strict clearance directly beneath the hut, porch, eastern windbreak, and chull/sheep pen
            // (plus the family sacred stone ring in Shinovar).
            let hut_d = xy.distance(site.pos) as f32;
            let pen_rel = xy - (site.pos + DVec2::new(-3.5, -11.5));
            let shin_sacred_d = if site.biome == Biome::Shinovar {
                xy.distance(site.pos + DVec2::new(-10.5, 8.0)) as f32
            } else {
                999.0
            };
            let in_struct_pad = hut_d < 9.5
                || (pen_rel.x.abs() < 9.2 && pen_rel.y.abs() < 7.6)
                || shin_sacred_d < 4.8
                || (site.biome != Biome::Shinovar
                    && (xy.x - (site.pos.x + 8.2)).abs() < 2.6
                    && (xy.y - (site.pos.y - 1.0)).abs() < 8.0);

            if !in_struct_pad && norm > 1.16 {
                continue;
            }

            if in_struct_pad || norm < 0.66 {
                // Inner trodden dirt yard around hut & chull pen.
                cleared = true;
                ground = Ground::TroddenEarth;
            } else if norm < 1.14 {
                // Organic mottled rocky/shrub transition border: fingers of trodden earth
                // interleave with weathered shale/cremstone and pockets of natural flora!
                let dirt_t = 1.0 - smoothstep(0.62, 1.06, norm);
                let mottle = 0.5 + 0.5 * (yard_n * 0.55 + edge_n * 0.45);
                if mottle < dirt_t * 0.92 {
                    cleared = true;
                    ground = Ground::TroddenEarth;
                } else if mottle < dirt_t * 1.25 + 0.14 {
                    // Rocky scree/shale perimeter ring — leave uncleared so rockbuds &
                    // shalebark shrubs hug the yard edges naturally!
                    if !matches!(geo.biome, Biome::Shinovar | Biome::NightwatcherValley) {
                        ground = if edge_n > 0.1 {
                            Ground::Shale
                        } else {
                            Ground::Cremstone
                        };
                    }
                }
            }
            continue;
        }

        // Effective footprint radius: compact for Monasteries (so surrounding Shinovar
        // forest hugs the monastery walls!) and multi-octave organic for Hamlets & Villages.
        let (eff_radius, edge_mottle_n) = match site.kind {
            SettlementKind::Monastery => {
                // If an authored hero SpotOverride sits on this Monastery, let the spot
                // control its exact cleared footprint so trees surround it closely.
                if ctx
                    .spots
                    .iter()
                    .any(|sp| sp.center.distance(site.pos) < 120.0)
                {
                    continue;
                }
                (82.0, 0.0)
            }
            SettlementKind::Hamlet | SettlementKind::Village => {
                let h_seed = site.seed as u64 ^ 0x4A11_7777;
                let warp = fbm2(h_seed, xy * (1.0 / 52.0), 3, 2.35, 0.52);
                let fine_e = grad_noise2(h_seed ^ 0x2222, xy * (1.0 / 9.0));
                let r = (site.radius_m * (0.94 + warp * 0.24 + fine_e * 0.07))
                    .max(site.radius_m * 0.62);
                (r, warp * 0.55 + fine_e * 0.45)
            }
            _ => (site.radius_m, 0.0),
        };
        if raw_d > eff_radius * 1.08 {
            continue;
        }

        let norm = raw_d / eff_radius.max(1.0);
        // Keep wet riverbank cobble/silt shoals natural & uncleared for bank flora!
        if bank_fade < 0.45 {
            continue;
        }

        // Hamlets & outer village fringes feather organically into natural ground + border shrubs.
        if matches!(site.kind, SettlementKind::Hamlet | SettlementKind::Village) && norm > 0.72 {
            let dirt_t = 1.0 - smoothstep(0.70, 1.04, norm);
            let mottle = 0.5 + 0.5 * edge_mottle_n;
            if mottle < dirt_t * 0.95 {
                cleared = true;
                if ground != Ground::Cobble {
                    ground = Ground::TroddenEarth;
                }
            } else if mottle < dirt_t * 1.25 + 0.12
                && !matches!(geo.biome, Biome::Shinovar | Biome::NightwatcherValley)
            {
                ground = Ground::Shale;
            }
            continue;
        }

        let is_shin = site.biome == Biome::Shinovar || geo.biome == Biome::Shinovar;
        if !(is_shin
            && matches!(
                site.kind,
                SettlementKind::Capital | SettlementKind::City | SettlementKind::Town
            )
            && raw_d >= 92.0)
        {
            cleared = true;
        }

        if norm <= 0.98 {
            ground = match site.kind {
                SettlementKind::Capital | SettlementKind::City | SettlementKind::Town => {
                    if is_shin {
                        if raw_d < 86.0 {
                            Ground::Road
                        } else if raw_d < 105.0 {
                            Ground::TroddenEarth
                        } else {
                            // Shinovar cities weave colorful clay-and-timber cottages amid lush green soil & gardens!
                            Ground::ShinGrass
                        }
                    } else if norm < 0.72 {
                        Ground::Cobble
                    } else if ground != Ground::Cobble {
                        Ground::TroddenEarth
                    } else {
                        ground
                    }
                }
                SettlementKind::Monastery => {
                    if is_shin {
                        // Shinovar soldier/shaman monasteries stand on bare exposed stone!
                        Ground::HighlandRock
                    } else {
                        Ground::Cobble
                    }
                }
                SettlementKind::Urithiru => Ground::Cobble,
                SettlementKind::Warcamp => {
                    if norm < 0.24 {
                        Ground::Cobble
                    } else {
                        Ground::TroddenEarth
                    }
                }
                SettlementKind::Village => {
                    if norm < 0.26 && !is_shin {
                        Ground::Cobble
                    } else if norm < 0.26 {
                        Ground::Road
                    } else {
                        Ground::TroddenEarth
                    }
                }
                SettlementKind::Hamlet | SettlementKind::ShepherdHut => Ground::TroddenEarth,
                SettlementKind::PurelakeStiltVillage => ground,
            };
        }
    }

    // 3b. Paved aprons around cisterns.
    if !geo.is_water && geo.chasm < 0.25 && geo.wetness < 0.90 {
        for site in &ctx.sites {
            if let Some((cis_pos, cis_r)) = cistern_spec(site)
                && xy.distance(cis_pos) as f32 <= cis_r + 1.5
            {
                cleared = true;
                ground = Ground::Cobble;
            }
        }
    }

    // 4. Authored SpotOverrides (highest precedence!).
    for sp in &ctx.spots {
        let d = xy.distance(sp.center) as f32;
        if d > sp.radius_m * 1.04 {
            continue;
        }
        let norm = d / sp.radius_m.max(1.0);
        let mut keep_rocky_flora_pocket = false;
        if sp.clear_flora {
            if sp.ground == Some(Ground::ShinGrass) {
                // Natural parkland / monastery spot: clear only the inner built enclosure
                // plus each authored building's footprint so lush Shinovar forest hugs the walls!
                let inner_clear = d < (sp.radius_m * 0.26).clamp(80.0, 140.0);
                let near_solid = sp.solids.iter().any(|s| {
                    let sx = sp.center.x + s.pos.x as f64;
                    let sy = sp.center.y + s.pos.y as f64;
                    let pad = s.half.x.max(s.half.y) as f64 + 12.0;
                    (xy.x - sx).abs() < pad && (xy.y - sy).abs() < pad
                });
                if inner_clear || near_solid {
                    cleared = true;
                }
            } else if sp.ground == Some(Ground::TroddenEarth) && d > 65.0 {
                // Warcamp-style fortified camp: leave compact rocky cremstone drainage gutters /
                // perimeter outcrops uncleared so hardy Roshar Rockbuds cling to the edges and
                // visibly retract their tendrils during Highstorms!
                let rel = xy - sp.center;
                let off_avenues = rel.x.abs() > 22.0 && rel.y.abs() > 22.0;
                let pocket_n = grad_noise2(0x40CB_BD01, xy * (1.0 / 16.0));
                if off_avenues && pocket_n > 0.44 {
                    let near_solid = sp.solids.iter().any(|s| {
                        let sx = sp.center.x + s.pos.x as f64;
                        let sy = sp.center.y + s.pos.y as f64;
                        let pad = s.half.x.max(s.half.y) as f64 + 10.0;
                        (xy.x - sx).abs() < pad && (xy.y - sy).abs() < pad
                    });
                    if !near_solid {
                        keep_rocky_flora_pocket = true;
                        cleared = false;
                    } else {
                        cleared = true;
                    }
                } else {
                    cleared = true;
                }
            } else {
                cleared = true;
            }
        }
        // Trodden ground frays out instead of ending in a drawn circle.
        let fray = if sp.ground == Some(Ground::TroddenEarth) && norm > 0.5 {
            let n = grad_noise2(0x40CB_BD02, xy * (1.0 / 19.0)) * 0.65
                + grad_noise2(0x40CB_BD03, xy * (1.0 / 6.0)) * 0.35;
            (7.0 + 16.0 * n) / sp.radius_m.max(1.0)
        } else {
            0.0
        };
        if let Some(g) = sp.ground
            && norm + fray.max(0.0) <= 0.96
        {
            ground = if keep_rocky_flora_pocket {
                Ground::Cremstone
            } else {
                g
            };
        }
    }

    if let Some(scene) = ctx.world.active_scene()
        && !scene.paint.is_empty()
        && !geo.is_water
    {
        let p = (xy - scene.center()).as_vec2();
        let fray = grad_noise2(0x5CE4_E001, xy * (1.0 / 23.0)) * 9.0
            + grad_noise2(0x5CE4_E002, xy * (1.0 / 7.0)) * 4.0;
        for paint in &scene.paint {
            // It frays inwards only, so that nothing changes beyond the scene.
            if paint.area.distance(p) + 6.0 + fray.max(-6.0) <= 0.0 {
                ground = paint.ground;
            }
        }
    }

    // 5. The only levelled ground: authored entries, in order.
    let height = flattened_height(xy, geo.height, ctx.spots.iter().copied(), |sp| {
        cleared = true;
        shore_sdf_m = -16.0;
        water_flow = 0.0;
        wetness = wetness.min(0.4);
        if ground.is_water() || matches!(ground, Ground::ChasmRock | Ground::Snow) {
            ground = sp.ground.unwrap_or(Ground::Cremstone);
        }
    });

    HabMod {
        height,
        ground,
        wetness: wetness.clamp(0.0, 1.0),
        shore_sdf_m: shore_sdf_m.clamp(-16.0, 16.0),
        water_flow: water_flow.clamp(0.0, 1.0),
        cleared,
    }
}

/// The height-only path used by flight and the full ground painter must
/// apply the same authored terraces, including their feathered margins.
pub(crate) fn flattened_height<'a>(
    xy: DVec2,
    mut height: f32,
    spots: impl Iterator<Item = &'a SpotOverride>,
    mut clear: impl FnMut(&SpotOverride),
) -> f32 {
    for sp in spots {
        for f in &sp.flatten {
            let w = f.weight((xy - sp.center).as_vec2());
            if w > 0.0 {
                height += (f.level_m - height) * w;
                if w > 0.5 {
                    clear(sp);
                }
            }
        }
    }
    height
}

/// Parts of a building may stand up to this far from its anchor, so anchors this far outside an area
/// still have to be evaluated.
const BUILDING_REACH_M: f64 = 24.0;

/// The solids of one spot that stand in `node`.
pub(crate) fn emit_spot(
    sp: &SpotOverride,
    node: EmitArea,
    final_height: &mut impl FnMut(DVec2) -> f32,
    out: &mut Vec<Solid>,
) {
    let origin = node.origin_m();
    let max_xy = origin + DVec2::splat(node.size_m());
    let in_node = |p: DVec2| p.x >= origin.x && p.x < max_xy.x && p.y >= origin.y && p.y < max_xy.y;
    for ship in &sp.ships {
        crate::ships::emit(ship, |s| {
            let p = sp.center + s.pos.truncate().as_dvec2();
            if in_node(p) && s.min_lod <= node.lod {
                let pos = (p - origin).as_vec2().extend(s.pos.z);
                out.push(Solid { pos, ..s });
            }
        });
    }
    for bridge in &sp.bridges {
        let middle = sp.center + ((bridge.from + bridge.to) * 0.5).as_dvec2();
        if !in_node(middle) {
            continue;
        }
        crate::bridges::emit(
            bridge,
            |p| final_height(sp.center + p),
            |s| {
                if s.min_lod <= node.lod {
                    let p = sp.center + s.pos.truncate().as_dvec2() - origin;
                    let pos = p.as_vec2().extend(s.pos.z);
                    out.push(Solid { pos, ..s });
                }
            },
        );
    }
    for s in &sp.solids {
        if s.min_lod > node.lod {
            continue;
        }
        let wx = sp.center.x + s.pos.x as f64;
        let wy = sp.center.y + s.pos.y as f64;
        let wp = DVec2::new(wx, wy);
        if !in_node(wp) {
            continue;
        }
        let base_z = final_height(wp);
        let mut placed = *s;
        placed.pos = Vec3::new(
            (wx - origin.x) as f32,
            (wy - origin.y) as f32,
            base_z + s.pos.z,
        );
        out.push(placed);
        if sp.ground != Some(Ground::PurelakeWater) {
            out.extend(authored_foundation(&placed, base_z, |q| {
                final_height(wp + q.as_dvec2())
            }));
        }
    }
}

/// Emit all architectural & prop `Solid`s for `node` whose centres fall inside `node`
/// and whose `min_lod <= node.lod`.
///
/// Which solids exist, and where, must not depend on the area's bounds or `lod`: object cells of
/// different sizes each take their share of this one placement (see `objects.rs`). `ctx` therefore
/// has to cover a margin around the area.
pub fn emit_habitation_solids<F>(
    world: &WorldPack,
    node: EmitArea,
    ctx: &ZoneHabContext<'_>,
    mut final_height: F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    let origin = node.origin_m();
    let size = node.size_m();
    let max_xy = origin + DVec2::splat(size);

    let in_node = |p: DVec2| p.x >= origin.x && p.x < max_xy.x && p.y >= origin.y && p.y < max_xy.y;

    // 1. Hand-authored SpotOverride solids (highest priority, any LOD matching min_lod). Those of a
    //    scene come later, see `objects.rs`.
    for sp in &world.spots {
        if ctx.spots.iter().any(|near| std::ptr::eq(*near, sp)) {
            emit_spot(sp, node, &mut final_height, out);
        }
    }

    // Below LOD 5, only SpotOverride / MacroLandmark solids appear (MacroLandmarks are drawn globally by renderer).
    if node.lod < 5 {
        return;
    }

    // 2. Procedural architecture for every overlapping SiteInfo (canonical + wilderness).
    for site in &ctx.sites {
        // Check if this site has an authored SpotOverride directly on top of its core
        // (e.g. Urithiru or Kholinar palace) so we avoid overlapping the exact center keep.
        let has_hero_spot_core = world
            .spots
            .iter()
            .any(|sp| sp.center.distance(site.pos) < (sp.radius_m * 0.75) as f64);

        let has_oathgate_in_spot = world.spots.iter().any(|sp| {
            sp.center.distance(site.pos) < (sp.radius_m as f64 + 140.0)
                && sp.solids.iter().any(|s| s.shape == Shape::OathgateRing)
        });

        // Nightwatcher's Valley is strictly wild & uninhabited (only authored edge SpotOverrides apply).
        if site.biome == Biome::NightwatcherValley {
            continue;
        }

        let style = ArchStyle::from_site(site.biome, site.nation_id);

        // Oathgate platform (every settlement with has_oathgate == true, unless an authored
        // hero SpotOverride already placed an OathgateRing on this site!).
        if site.has_oathgate
            && planned_city(world, site.pos).is_none()
            && !has_oathgate_in_spot
            && node.lod >= 5
        {
            // Place slightly west-south-west of core if a hero spot occupies exact center.
            let og_pos = if has_hero_spot_core {
                site.pos + DVec2::new(-75.0, -55.0)
            } else {
                site.pos + DVec2::new(-32.0, 0.0)
            };
            if in_node(og_pos) {
                let (mut lo, mut z) = (f32::MAX, f32::MIN);
                for k in 0..8 {
                    let rim = DVec2::from_angle(k as f64 * std::f64::consts::FRAC_PI_4) * 26.0;
                    let g = final_height(og_pos + rim);
                    (lo, z) = (lo.min(g), z.max(g));
                }
                let lx = (og_pos.x - origin.x) as f32;
                let ly = (og_pos.y - origin.y) as f32;
                // Stone circular plinth reaching down to the lowest ground around it.
                let (top, bottom) = (z + 2.8, lo - 1.0);
                out.push(Solid {
                    pos: Vec3::new(lx, ly, (top + bottom) * 0.5),
                    rot: Quat::IDENTITY,
                    half: Vec3::new(26.0, 26.0, (top - bottom) * 0.5),
                    shape: Shape::Cylinder,
                    material: Material::DarkAshlar,
                    tint: [0.85, 0.86, 0.90],
                    min_lod: 5,
                });
                // Carved bronze Oathgate ring!
                out.push(Solid {
                    pos: Vec3::new(lx, ly, z + 3.2),
                    rot: Quat::IDENTITY,
                    half: Vec3::new(22.5, 22.5, 1.1),
                    shape: Shape::OathgateRing,
                    material: Material::Bronze,
                    tint: [1.06, 0.92, 0.72],
                    min_lod: 5,
                });
                // Infused Stormlight keyhole pillar at detailed LOD.
                if node.lod >= 9 {
                    out.push(Solid {
                        pos: Vec3::new(lx, ly, z + 5.2),
                        rot: Quat::IDENTITY,
                        half: Vec3::new(1.8, 1.8, 1.6),
                        shape: Shape::Cylinder,
                        material: Material::StormlightGlass,
                        tint: [0.75, 0.95, 1.25],
                        min_lod: 9,
                    });
                }
            }
        }

        // Aimia has ZERO living cities, villages, or shepherd huts (ruins are handled by SpotOverrides & emit_aimian_ruins).
        if site.biome == Biome::AimianRuins {
            continue;
        }

        if let Some(city) = planned_city(world, site.pos) {
            city.emit(world, node, out);
            continue;
        }

        match site.kind {
            SettlementKind::Capital | SettlementKind::City | SettlementKind::Town => {
                emit_city(
                    world,
                    site,
                    style,
                    has_hero_spot_core,
                    &ctx.spots,
                    node,
                    origin,
                    max_xy,
                    &mut final_height,
                    out,
                );
            }
            SettlementKind::Warcamp => {
                emit_warcamp(
                    world,
                    site,
                    has_hero_spot_core,
                    &ctx.spots,
                    node,
                    origin,
                    max_xy,
                    &mut final_height,
                    out,
                );
            }
            SettlementKind::Village | SettlementKind::Hamlet => {
                emit_village(
                    world,
                    site,
                    style,
                    node,
                    origin,
                    max_xy,
                    &mut final_height,
                    out,
                );
            }
            SettlementKind::ShepherdHut => {
                emit_shepherd_hut(site, style, node, origin, max_xy, &mut final_height, out);
            }
            SettlementKind::PurelakeStiltVillage => {
                // Fu Abra has a complete authored village, including the
                // platforms. Do not scatter another set of huts through it.
                if !has_hero_spot_core {
                    emit_purelake_stilt_village(site, node, origin, max_xy, out);
                }
            }
            SettlementKind::Monastery => {
                if !has_hero_spot_core {
                    emit_monastery(site, style, node, origin, max_xy, &mut final_height, out);
                }
            }
            SettlementKind::Urithiru => {
                // Urithiru's colossal tower is provided by MacroLandmark/SpotOverride;
                // emit surrounding outer defense plinths if no spot covers them.
                if !has_hero_spot_core && node.lod >= 5 && in_node(site.pos) {
                    let mut z = f32::MAX;
                    for k in 0..12 {
                        let rim = DVec2::from_angle(k as f64 * TAU as f64 / 12.0) * 150.0;
                        z = z.min(final_height(site.pos + rim));
                    }
                    for tier in 0..5 {
                        let r = 210.0 - tier as f32 * 30.0;
                        out.push(Solid {
                            pos: Vec3::new(
                                (site.pos.x - origin.x) as f32,
                                (site.pos.y - origin.y) as f32,
                                z + tier as f32 * 52.0 + 26.0,
                            ),
                            rot: Quat::IDENTITY,
                            half: Vec3::new(r, r * 0.72, 26.0),
                            shape: Shape::SteppedTier,
                            material: Material::DarkAshlar,
                            tint: [0.84, 0.86, 0.90],
                            min_lod: 5,
                        });
                    }
                }
            }
        }
    }

    // Stilt hamlets never modify the ground. Only look for them in object
    // cells that can actually draw their platforms, including the outer ring.
    if node.lod >= 8 {
        let start = ((origin - 165.0) / STILT_CELL_M).floor().as_i64vec2();
        let end = ((max_xy + 165.0) / STILT_CELL_M).floor().as_i64vec2();
        for cy in start.y..=end.y {
            for cx in start.x..=end.x {
                if let Some(site) = eval_proc_stilt_village(world, cx, cy, &world.settlements) {
                    emit_purelake_stilt_village(&site, node, origin, max_xy, out);
                }
            }
        }
    }

    // 3. Occasional Alethi assault / permanent timber bridges spanning Shattered Plains chasms (LOD >= 9).
    if node.lod >= 9 {
        emit_shattered_plains_bridges(world, node, ctx, origin, max_xy, out);
    }

    // 4. Trade Road River/Creek Arched Bridges & Roadside Storm-Shelter Waystations (LOD >= 8).
    if node.lod >= 8 && !ctx.roads.is_empty() {
        emit_road_bridges_and_shelters(world, node, ctx, origin, max_xy, &mut final_height, out);
    }

    // 5. Village footbridges (LOD >= 10).
    if node.lod >= 10 && !ctx.sites.is_empty() {
        emit_lane_bridges(world, node, ctx, origin, max_xy, &mut final_height, out);
    }

    // 6. Sparse Weathered Ancient Ruins: Aimian Cyclopean Stone Ruins (`Biome::AimianRuins`)
    //    and Ancient Natan Granite Ruins (`Biome::StormBarrens`) at LOD >= 8!
    if node.lod >= 8 {
        emit_aimian_ruins(world, node, ctx, origin, max_xy, &mut final_height, out);
        emit_natan_ruins(world, node, ctx, origin, max_xy, &mut final_height, out);
    }
}

/// How a building meets sloping ground.
#[derive(Clone, Copy, Debug)]
struct Seat {
    /// Ground floor level.
    z: f32,
    /// Lowest ground under the footprint.
    lo: f32,
}

/// Floor level for a footprint of half size `half`, or `None` where the ground falls by more than
/// `max_grade` across it. The floor lies between the middle and the highest corner: the uphill side
/// is dug in a little, and `emit_foundation` fills the gap below the downhill side.
fn seat<F: FnMut(DVec2) -> f32>(
    final_height: &mut F,
    pos: DVec2,
    half: (f32, f32),
    yaw: f32,
    max_grade: f32,
) -> Option<Seat> {
    let mid = final_height(pos);
    let (mut lo, mut hi) = (mid, mid);
    let turn = DVec2::from_angle(yaw as f64);
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let z = final_height(pos + turn.rotate(DVec2::new(half.0 as f64 * sx, half.1 as f64 * sy)));
        (lo, hi) = (lo.min(z), hi.max(z));
    }
    (hi - lo <= max_grade * 2.0 * half.0.hypot(half.1)).then_some(Seat {
        z: mid + (hi - mid) * 0.5,
        lo,
    })
}

/// Plinth from below the lowest ground under a building up to its floor. Nothing on level ground.
#[allow(clippy::too_many_arguments)]
fn emit_foundation(
    pos: DVec2,
    at: Seat,
    half: (f32, f32),
    yaw: f32,
    style: ArchStyle,
    min_lod: u8,
    node_lod: u8,
    origin: DVec2,
    max_xy: DVec2,
    out: &mut Vec<Solid>,
) {
    if at.z - at.lo < 0.25 {
        return;
    }
    let (material, tint) = match style {
        ArchStyle::Shin | ArchStyle::Reshi => (Material::Timber, [0.74, 0.66, 0.54]),
        ArchStyle::Makabak | ArchStyle::Iriali | ArchStyle::Kharbranth => {
            (Material::PaleLimestone, [0.80, 0.77, 0.70])
        }
        _ => (Material::FieldStone, [0.80, 0.78, 0.74]),
    };
    let (top, bottom) = (at.z + 0.12, at.lo - 0.7);
    push_if_in_node(
        pos,
        (top + bottom) * 0.5,
        Quat::from_rotation_z(yaw),
        Vec3::new(half.0 + 0.35, half.1 + 0.35, (top - bottom) * 0.5),
        Shape::Box,
        material,
        tint,
        min_lod,
        node_lod,
        origin,
        max_xy,
        out,
    );
}

/// Masonry under an authored solid that rests on the ground but overhangs its downhill side.
/// Bridges and balconies stay free. `ground` takes offsets from the solid's centre.
fn authored_foundation(
    s: &Solid,
    base_z: f32,
    mut ground: impl FnMut(glam::Vec2) -> f32,
) -> Option<Solid> {
    const DEEPEST_M: f32 = 16.0;
    let bottom = s.pos.z - s.half.z;
    let upright = s.rot.x.abs() + s.rot.y.abs() < 1e-3;
    if !upright
        || !(-6.0..=1.2).contains(&(bottom - base_z))
        || s.half.x.min(s.half.y) < 1.5
        || matches!(s.shape, Shape::Rock)
        || matches!(s.material, Material::Timber | Material::StormlightGlass)
    {
        return None;
    }
    let mut lo = f32::MAX;
    for i in 0..9 {
        let u = glam::Vec2::new((i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0) * 0.96;
        lo = lo.min(ground(
            (s.rot * (u * s.half.truncate()).extend(0.0)).truncate(),
        ));
    }
    if !(0.35..DEEPEST_M).contains(&(bottom - lo)) {
        return None;
    }
    let (top, bottom) = (bottom + 0.3, lo - 0.8);
    Some(Solid {
        pos: s.pos.truncate().extend((top + bottom) * 0.5),
        half: s.half.truncate().extend((top - bottom) * 0.5),
        shape: match s.shape {
            Shape::Cylinder | Shape::Dome | Shape::OathgateRing => Shape::Cylinder,
            _ => Shape::Box,
        },
        tint: s.tint.map(|c| c * 0.92),
        ..*s
    })
}

/// Half size and yaw of the ground floor that `emit_dwelling` builds for the same arguments.
fn dwelling_footprint(scale: f32, style: ArchStyle, seed_h: u64) -> ((f32, f32), f32) {
    let v1 = u64_to_f32(seed_h);
    let v2 = u64_to_f32(splitmix64(seed_h));
    let (lx, ly) = ((5.2 + v1 * 3.8) * scale, (4.0 + v2 * 2.8) * scale);
    let quarter = (seed_h & 3) as f32 * FRAC_PI_2;
    match style {
        ArchStyle::Vorin => ((lx, ly), 0.0),
        ArchStyle::Makabak => ((lx * 0.80, ly * 0.82), quarter),
        ArchStyle::Shin => ((lx, ly), u64_to_f32(splitmix64(seed_h ^ 0x99)) * PI),
        ArchStyle::Purelake => ((ly, ly), 0.0),
        ArchStyle::Iriali => ((lx * 0.88, ly * 0.88), quarter),
        ArchStyle::Reshi => (
            (lx * 0.90 + 1.0, ly * 0.88 + 1.0),
            u64_to_f32(splitmix64(seed_h ^ 0x4E51)) * PI,
        ),
        ArchStyle::Kharbranth => ((lx * 0.92, ly * 0.90), quarter),
        ArchStyle::Thaylen => ((lx * 0.92, ly * 0.88), (seed_h & 1) as f32 * FRAC_PI_2),
    }
}

/// A dwelling on its foundation, or nothing where the ground is too steep to build on.
#[allow(clippy::too_many_arguments)]
fn emit_seated_dwelling<F: FnMut(DVec2) -> f32>(
    pos: DVec2,
    scale: f32,
    style: ArchStyle,
    tint: [f32; 3],
    seed_h: u64,
    min_lod: u8,
    node_lod: u8,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) {
    let (half, yaw) = dwelling_footprint(scale, style, seed_h);
    let Some(at) = seat(final_height, pos, half, yaw, style.build_grade()) else {
        return;
    };
    emit_foundation(
        pos, at, half, yaw, style, min_lod, node_lod, origin, max_xy, out,
    );
    emit_dwelling(
        pos, at.z, scale, style, tint, seed_h, min_lod, node_lod, origin, max_xy, out,
    );
}

/// A wall from `a` to `b` in pieces short enough to follow the ground, each reaching below the
/// lowest ground under it. Gaps stay open where `ok` rejects a piece or the ground is a cliff.
#[allow(clippy::too_many_arguments)]
fn emit_draped_wall<F: FnMut(DVec2) -> f32>(
    a: DVec2,
    b: DVec2,
    height: f32,
    half_thick: f32,
    piece_m: f64,
    material: Material,
    tint: [f32; 3],
    min_lod: u8,
    node_lod: u8,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    mut ok: impl FnMut(DVec2, f32) -> bool,
    out: &mut Vec<Solid>,
) {
    let n = (a.distance(b) / piece_m).ceil().max(1.0) as usize;
    let len = a.distance(b) / n as f64;
    let yaw = (b - a).y.atan2((b - a).x) as f32;
    for i in 0..n {
        let end = |k: usize| a.lerp(b, k as f64 / n as f64);
        let mid = (end(i) + end(i + 1)) * 0.5;
        // Only the area that owns the piece needs its ground.
        if mid.x < origin.x || mid.x >= max_xy.x || mid.y < origin.y || mid.y >= max_xy.y {
            continue;
        }
        let z = final_height(mid);
        let (za, zb) = (final_height(end(i)), final_height(end(i + 1)));
        let (lo, hi) = (z.min(za).min(zb), z.max(za).max(zb));
        if hi - lo > len as f32 * 0.45 || !ok(mid, z) {
            continue;
        }
        let (top, bottom) = (hi.min(z + height * 0.5) + height, lo - 1.0);
        push_if_in_node(
            mid,
            (top + bottom) * 0.5,
            Quat::from_rotation_z(yaw),
            Vec3::new(
                len as f32 * 0.5 + half_thick * 0.4,
                half_thick,
                (top - bottom) * 0.5,
            ),
            Shape::Box,
            material,
            tint,
            min_lod,
            node_lod,
            origin,
            max_xy,
            out,
        );
    }
}

/// A chasm crossing between two plateau lips.
struct Crossing {
    a: DVec2,
    b: DVec2,
    za: f32,
    zb: f32,
}

/// Longest gap a timber assault bridge spans.
const CHASM_BRIDGE_M: f64 = 46.0;

/// The first chasm met from `from` along `dir` within `reach`, if a timber bridge can span it.
fn find_chasm_crossing(world: &WorldPack, from: DVec2, dir: DVec2, reach: f64) -> Option<Crossing> {
    const STEP: f64 = 4.0;
    let base = land(world).base()?;
    let depth = |d: f64| base.chasms.sample(from + dir * d, 1.0).depth_m;
    // Plateau tops carry shallow wear; a wall is a drop below the ground a few steps back.
    let mut d = 0.0;
    let mut top = depth(0.0);
    if top > 12.0 {
        return None;
    }
    while d < reach {
        d += STEP;
        let here = depth(d);
        if here > top + 10.0 {
            let near = d - 2.0 * STEP;
            let near_depth = depth(near);
            let mut far = d;
            while far - near <= CHASM_BRIDGE_M {
                far += STEP;
                if depth(far) < near_depth + 5.0 && depth(far + STEP) < near_depth + 5.0 {
                    let b = far + STEP;
                    let (a, b) = (from + dir * near, from + dir * b);
                    let level = |p| geo_sample(world, p).height;
                    let (za, zb) = (level(a), level(b));
                    let span = a.distance(b) as f32;
                    return ((za - zb).abs() < span * 0.2).then_some(Crossing { a, b, za, zb });
                }
            }
            return None;
        }
        top = here;
    }
    None
}

/// Pitched timber bridge on stone abutments sunk into both lips of a chasm.
fn emit_chasm_bridge(
    c: &Crossing,
    half_width: f32,
    node_lod: u8,
    origin: DVec2,
    max_xy: DVec2,
    out: &mut Vec<Solid>,
) {
    let delta = c.b - c.a;
    let span = delta.length() as f32;
    let yaw = delta.y.atan2(delta.x) as f32;
    let pitch = -((c.zb - c.za) / span).atan();
    let rot = Quat::from_rotation_z(yaw) * Quat::from_rotation_y(pitch);
    let mid = (c.a + c.b) * 0.5;
    let deck_z = (c.za + c.zb) * 0.5 + 0.42;
    let long = (span * 0.5 + 2.0) / pitch.cos();
    push_if_in_node(
        mid,
        deck_z,
        rot,
        Vec3::new(long, half_width, 0.46),
        Shape::Box,
        Material::Timber,
        [0.82, 0.74, 0.62],
        9,
        node_lod,
        origin,
        max_xy,
        out,
    );
    for (p, z) in [(c.a, c.za), (c.b, c.zb)] {
        push_if_in_node(
            p,
            z - 3.6,
            Quat::from_rotation_z(yaw),
            Vec3::new(2.3, half_width + 0.3, 4.15),
            Shape::Box,
            Material::FieldStone,
            [0.86, 0.83, 0.77],
            9,
            node_lod,
            origin,
            max_xy,
            out,
        );
    }
    for side in [-1.0f32, 1.0] {
        let off = rot * Vec3::new(0.0, side * (half_width - 0.2), 0.62);
        push_if_in_node(
            mid + off.truncate().as_dvec2(),
            deck_z + off.z,
            rot,
            Vec3::new(long - 0.5, 0.22, 0.45),
            Shape::Box,
            Material::Timber,
            [0.72, 0.64, 0.52],
            10,
            node_lod,
            origin,
            max_xy,
            out,
        );
    }
}

/// Assault bridges over chasms of the Shattered Plains, more of them near the warcamps.
fn emit_shattered_plains_bridges(
    world: &WorldPack,
    node: EmitArea,
    ctx: &ZoneHabContext<'_>,
    origin: DVec2,
    max_xy: DVec2,
    out: &mut Vec<Solid>,
) {
    const CELL_M: f64 = 160.0;
    const SEARCH_M: f64 = 80.0;
    // Everything a cell can place lies this close to its probe point.
    let reach = SEARCH_M + CHASM_BRIDGE_M + 12.0;
    let Some(base) = land(world).base() else {
        return;
    };
    let lo = ((origin - reach) / CELL_M).floor();
    let hi = ((max_xy + reach) / CELL_M).floor();
    for iy in lo.y as i64..=hi.y as i64 {
        for ix in lo.x as i64..=hi.x as i64 {
            let h = hash2(world.seed ^ 0xB41D_6E01, ix, iy);
            let from = DVec2::new(
                (ix as f64 + 0.25 + 0.5 * u64_to_f32(splitmix64(h)) as f64) * CELL_M,
                (iy as f64 + 0.25 + 0.5 * u64_to_f32(splitmix64(h ^ 0x55)) as f64) * CELL_M,
            );
            if (from - origin).min_element() < -reach
                || (from - max_xy).max_element() >= reach
                || base.chasms.inside(from) <= 0.25
            {
                continue;
            }
            let near_camp = world
                .settlements
                .iter()
                .any(|s| s.kind == SettlementKind::Warcamp && s.pos.distance(from) < 12_000.0);
            if u64_to_f32(h) > if near_camp { 0.55 } else { 0.22 } {
                continue;
            }
            let authored = ctx
                .spots
                .iter()
                .any(|sp| from.distance(sp.center) < sp.radius_m as f64 * 1.04 + reach);
            if authored {
                continue;
            }
            let found = [DVec2::X, DVec2::Y, DVec2::NEG_X, DVec2::NEG_Y]
                .into_iter()
                .find_map(|d| find_chasm_crossing(world, from, d, SEARCH_M));
            if let Some(c) = found {
                emit_chasm_bridge(&c, 2.25, node.lod, origin, max_xy, out);
            }
        }
    }
}
#[inline]
#[allow(clippy::too_many_arguments)]
fn push_if_in_node(
    world_xy: DVec2,
    z: f32,
    rot: Quat,
    half: Vec3,
    shape: Shape,
    material: Material,
    tint: [f32; 3],
    min_lod: u8,
    node_lod: u8,
    origin: DVec2,
    max_xy: DVec2,
    out: &mut Vec<Solid>,
) {
    if min_lod > node_lod {
        return;
    }
    if world_xy.x >= origin.x
        && world_xy.x < max_xy.x
        && world_xy.y >= origin.y
        && world_xy.y < max_xy.y
    {
        out.push(Solid {
            pos: Vec3::new(
                (world_xy.x - origin.x) as f32,
                (world_xy.y - origin.y) as f32,
                z,
            ),
            rot,
            half,
            shape,
            material,
            tint,
            min_lod,
        });
    }
}

/// Place one culturally appropriate dwelling matching the regional `ArchStyle` vernacular.
#[allow(clippy::too_many_arguments)]
fn emit_dwelling(
    pos: DVec2,
    z: f32,
    scale: f32,
    style: ArchStyle,
    tint: [f32; 3],
    seed_h: u64,
    min_lod: u8,
    node_lod: u8,
    origin: DVec2,
    max_xy: DVec2,
    out: &mut Vec<Solid>,
) {
    let v1 = u64_to_f32(seed_h);
    let v2 = u64_to_f32(splitmix64(seed_h));
    let v3 = u64_to_f32(splitmix64(seed_h ^ 0x51A7));
    let lx = (5.2 + v1 * 3.8) * scale;
    let ly = (4.0 + v2 * 2.8) * scale;
    let lz = (2.6 + v1 * 1.8) * scale;

    match style {
        ArchStyle::Vorin => {
            // East-sloped storm-hardened StormWedge (`+X` ramps down to deflect highstorms!).
            let mat = if (seed_h & 3) == 0 {
                Material::DarkAshlar
            } else {
                Material::CremStone
            };
            push_if_in_node(
                pos,
                z + lz - 0.6,
                Quat::IDENTITY,
                Vec3::new(lx, ly, lz + 0.4),
                Shape::StormWedge,
                mat,
                tint,
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
            // Sheltered western (-X) timber porch / recessed doorway at fine LOD.
            if node_lod >= 10 {
                push_if_in_node(
                    pos + DVec2::new(-(lx as f64) - 1.1, 0.0),
                    z + lz * 0.55 - 0.2,
                    Quat::IDENTITY,
                    Vec3::new(1.3 * scale, ly * 0.55, lz * 0.55),
                    Shape::Box,
                    Material::Timber,
                    [0.85, 0.78, 0.72],
                    10,
                    node_lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
        ArchStyle::Makabak => {
            // Tall thin terraced apartment blocks, ochre plaster & pale limestone colonnades,
            // and polished bronze/limestone Dome civic accents (Azir, Emul, Tukar, Tashikk).
            let base_mat = if (seed_h & 1) == 0 {
                Material::OchrePlaster
            } else {
                Material::PaleLimestone
            };
            let yaw = (seed_h & 3) as f32 * FRAC_PI_2;
            let thin_x = lx * 0.80;
            let thin_y = ly * 0.82;
            let tall_z = lz * (1.42 + 0.55 * v3);
            push_if_in_node(
                pos,
                z + tall_z - 0.45,
                Quat::from_rotation_z(yaw),
                Vec3::new(thin_x, thin_y, tall_z + 0.2),
                Shape::Box,
                base_mat,
                tint,
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
            // Stepped upper terraced apartment story on >50% of blocks.
            let mut top_z = z + tall_z * 2.0 - 0.25;
            if (seed_h & 3) != 0 {
                let step_h = lz * (0.65 + 0.35 * v2);
                push_if_in_node(
                    pos,
                    top_z + step_h - 0.15,
                    Quat::from_rotation_z(yaw),
                    Vec3::new(thin_x * 0.74, thin_y * 0.74, step_h),
                    Shape::SteppedTier,
                    Material::PaleLimestone,
                    [0.95, 0.90, 0.78],
                    min_lod,
                    node_lod,
                    origin,
                    max_xy,
                    out,
                );
                top_z += step_h * 2.0 - 0.15;
            }
            // Domed civic & gilded bronze accents!
            if node_lod >= min_lod && (seed_h & 7) < 5 {
                let dr = thin_x.min(thin_y) * 0.76;
                let (dome_mat, dome_tint) = if (seed_h & 7) < 2 {
                    (Material::Bronze, [0.98, 0.84, 0.48])
                } else {
                    (Material::PaleLimestone, [0.98, 0.94, 0.84])
                };
                push_if_in_node(
                    pos,
                    top_z + dr * 0.32,
                    Quat::IDENTITY,
                    Vec3::new(dr, dr, dr * 0.68),
                    Shape::Dome,
                    dome_mat,
                    dome_tint,
                    min_lod,
                    node_lod,
                    origin,
                    max_xy,
                    out,
                );
            }
            // Pale limestone front colonnade pillars on larger Makabak buildings at fine LOD.
            if node_lod >= 10 && scale >= 1.15 {
                let (sy, cy) = yaw.sin_cos();
                for col_i in [-1.0f32, 0.0, 1.0] {
                    let lx_c = thin_x + 0.95;
                    let ly_c = col_i * thin_y * 0.62;
                    let wx = (lx_c * cy - ly_c * sy) as f64;
                    let wy = (lx_c * sy + ly_c * cy) as f64;
                    push_if_in_node(
                        pos + DVec2::new(wx, wy),
                        z + tall_z * 0.48,
                        Quat::IDENTITY,
                        Vec3::new(0.45 * scale, 0.40 * scale, tall_z * 0.52),
                        Shape::Cylinder,
                        Material::PaleLimestone,
                        [0.95, 0.91, 0.82],
                        10,
                        node_lod,
                        origin,
                        max_xy,
                        out,
                    );
                }
            }
        }
        ArchStyle::Shin => {
            // Shinovar Sacred Soil vernacular: pegged timber & painted clay cottages ONLY!
            // NEVER Material::PaleLimestone or stone masonry!
            const SHIN_CLAY_TINTS: [[f32; 3]; 4] = [
                [0.88, 0.64, 0.48], // warm terracotta clay
                [0.92, 0.78, 0.54], // sunlit ochre clay
                [0.84, 0.85, 0.70], // soft sage-cream plaster
                [0.86, 0.74, 0.58], // weathered warm timber
            ];
            let yaw = u64_to_f32(splitmix64(seed_h ^ 0x99)) * PI;
            let mat = if (seed_h & 3) < 2 {
                Material::Timber
            } else {
                Material::OchrePlaster
            };
            let shin_tint = SHIN_CLAY_TINTS[(seed_h as usize >> 4) % SHIN_CLAY_TINTS.len()];
            push_if_in_node(
                pos,
                z + lz - 0.35,
                Quat::from_rotation_z(yaw),
                Vec3::new(lx, ly, lz * 1.12),
                Shape::GableHouse,
                mat,
                shin_tint,
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
        }
        ArchStyle::Purelake => {
            // Canonical Purelake rockbud-domed stone building perched on a submerged flat stone block right at water level!
            let block_mat = if (seed_h & 1) == 0 {
                Material::CremStone
            } else {
                Material::FieldStone
            };
            let dome_r = lx.min(ly) * 0.92;
            let dome_h = (2.6 + v2 * 1.4) * scale;
            push_if_in_node(
                pos,
                z + 0.55,
                Quat::IDENTITY,
                Vec3::new(dome_r + 0.85, dome_r + 0.85, 0.85),
                Shape::Box,
                block_mat,
                [0.78, 0.77, 0.73],
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
            push_if_in_node(
                pos,
                z + 1.25 + dome_h * 0.45,
                Quat::IDENTITY,
                Vec3::new(dome_r, dome_r * (0.90 + 0.16 * v3), dome_h),
                Shape::Dome,
                Material::CremStone,
                [0.84, 0.82, 0.76],
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
        }
        ArchStyle::Iriali => {
            // Tall 3-4 story golden-ochre & pale limestone stepped coastal buildings (Iri & Rira) — NEVER StormWedge!
            const IRIALI_TINTS: [[f32; 3]; 4] = [
                [0.98, 0.88, 0.62], // sunlit Iriali gold-ochre
                [0.96, 0.82, 0.50], // warm amber plaster
                [0.99, 0.93, 0.76], // golden-warm pale limestone
                [0.94, 0.78, 0.48], // deep honey ochre
            ];
            let yaw = (seed_h & 3) as f32 * FRAC_PI_2;
            let base_mat = if (seed_h & 2) == 0 {
                Material::OchrePlaster
            } else {
                Material::PaleLimestone
            };
            let upper_mat = if base_mat == Material::OchrePlaster {
                Material::PaleLimestone
            } else {
                Material::OchrePlaster
            };
            let iri_tint = IRIALI_TINTS[(seed_h as usize >> 3) % IRIALI_TINTS.len()];
            let lower_h = lz * (1.65 + 0.45 * v3); // 2-3 lower stories
            let upper_h = lz * (0.85 + 0.35 * v2); // stepped 3rd-4th story!
            // Ground & mid stories (with -1.2 m footing for coastal bluff slopes)
            push_if_in_node(
                pos,
                z + lower_h - 1.2,
                Quat::from_rotation_z(yaw),
                Vec3::new(lx * 0.88, ly * 0.88, lower_h + 1.0),
                Shape::Box,
                base_mat,
                iri_tint,
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
            // Stepped 3rd-4th story terrace crown
            let upper_base = z + lower_h * 2.0 - 0.2;
            push_if_in_node(
                pos,
                upper_base + upper_h - 0.15,
                Quat::from_rotation_z(yaw),
                Vec3::new(lx * 0.68, ly * 0.68, upper_h),
                Shape::SteppedTier,
                upper_mat,
                [0.99, 0.92, 0.72],
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
            // Occasional gilded bronze rooftop cupola/finial
            if node_lod >= 9 && (seed_h & 7) == 0 {
                let cr = lx.min(ly) * 0.34;
                push_if_in_node(
                    pos,
                    upper_base + upper_h * 2.0 + cr * 0.35,
                    Quat::IDENTITY,
                    Vec3::new(cr, cr, cr * 0.65),
                    Shape::Dome,
                    Material::Bronze,
                    [1.14, 0.92, 0.42],
                    9,
                    node_lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
        ArchStyle::Reshi => {
            // Low woven/timber coastal pavilions, ledge tents (Canvas + Timber), and shell-plate decks!
            const RESHI_CANVAS_TINTS: [[f32; 3]; 4] = [
                [0.90, 0.50, 0.38], // warm coral canvas
                [0.94, 0.78, 0.42], // sunlit tropical ochre
                [0.36, 0.74, 0.72], // sea-teal woven cloth
                [0.93, 0.89, 0.76], // bleached shell-cream
            ];
            let yaw = u64_to_f32(splitmix64(seed_h ^ 0x4E51)) * PI;
            let deck_h = 0.55;
            let rx = lx * 0.90;
            let ry = ly * 0.88;
            let rz = (1.75 + v2 * 0.95) * scale;
            // Low timber / shell-plate boardwalk platform (sunk slightly to hug coastal shelves)
            push_if_in_node(
                pos,
                z + 0.25,
                Quat::from_rotation_z(yaw),
                Vec3::new(rx + 1.0, ry + 1.0, deck_h + 0.65),
                Shape::Box,
                Material::Timber,
                [0.82, 0.74, 0.60],
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
            // Woven Canvas coastal pavilion / ridge tent!
            let c_tint = RESHI_CANVAS_TINTS[(seed_h as usize >> 4) % RESHI_CANVAS_TINTS.len()];
            push_if_in_node(
                pos,
                z + deck_h + rz * 0.85,
                Quat::from_rotation_z(yaw),
                Vec3::new(rx, ry, rz),
                Shape::GableHouse,
                Material::Canvas,
                c_tint,
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
        }
        ArchStyle::Kharbranth => {
            // Washed-out polychrome blocky crem houses with flat/terrace roofs (reds, oranges, blues, yellows, violets)!
            // Grouped subtly by neighborhood district color + deterministic per-house variation.
            const KHARBRANTH_PALETTE: [[f32; 3]; 6] = [
                [0.86, 0.46, 0.38], // washed terracotta red
                [0.92, 0.64, 0.36], // warm ochre-orange
                [0.48, 0.65, 0.80], // muted coastal azure blue
                [0.92, 0.84, 0.50], // pale saffron yellow
                [0.68, 0.52, 0.74], // subdued violet (clothing district)
                [0.58, 0.74, 0.56], // washed sage-green (food district)
            ];
            let district_cell = hash2(
                0x4A4B_7A17,
                (pos.x / 110.0).floor() as i64,
                (pos.y / 110.0).floor() as i64,
            );
            let idx = if (seed_h & 3) == 0 {
                (seed_h as usize >> 3) % KHARBRANTH_PALETTE.len()
            } else {
                (district_cell as usize) % KHARBRANTH_PALETTE.len()
            };
            let kh_tint = KHARBRANTH_PALETTE[idx];
            let yaw = (seed_h & 3) as f32 * FRAC_PI_2;
            let block_h = lz * (1.28 + 0.52 * v3);
            let mat = if (seed_h & 2) == 0 {
                Material::OchrePlaster
            } else {
                Material::CremStone
            };
            // Deep cliff-bowl slope-hugging footing (-2.4 m) so terraced hillside houses never float!
            push_if_in_node(
                pos,
                z + block_h - 1.4,
                Quat::from_rotation_z(yaw),
                Vec3::new(lx * 0.92, ly * 0.90, block_h + 1.2),
                Shape::Box,
                mat,
                kh_tint,
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
            // Stepped flat-terrace upper story on ~55% of houses!
            if (seed_h & 7) < 4 {
                let top_h = lz * (0.55 + 0.30 * v2);
                push_if_in_node(
                    pos,
                    z + block_h * 2.0 - 0.3 + top_h,
                    Quat::from_rotation_z(yaw),
                    Vec3::new(lx * 0.66, ly * 0.66, top_h),
                    Shape::Box,
                    Material::CremStone,
                    [
                        (kh_tint[0] * 0.85 + 0.14).min(1.0),
                        (kh_tint[1] * 0.85 + 0.14).min(1.0),
                        (kh_tint[2] * 0.85 + 0.14).min(1.0),
                    ],
                    min_lod,
                    node_lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
        ArchStyle::Thaylen => {
            // Steep-roofed stone & weathered timber GableHouse merchant quarters (Thaylenah)!
            let yaw = (seed_h & 1) as f32 * FRAC_PI_2;
            let stone_h = lz * 0.72;
            let gable_h = lz * (1.18 + 0.32 * v3);
            let stone_mat = if (seed_h & 2) == 0 {
                Material::CremStone
            } else {
                Material::PaleLimestone
            };
            // Sturdy ground-floor stone merchant warehouse base (slope-hugging footing)
            push_if_in_node(
                pos,
                z + stone_h - 1.2,
                Quat::from_rotation_z(yaw),
                Vec3::new(lx * 0.92, ly * 0.88, stone_h + 1.1),
                Shape::Box,
                stone_mat,
                [0.80, 0.82, 0.85],
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
            // Steep-pitched weathered timber / blue-slate roofed upper merchant story!
            let (roof_mat, roof_tint) = if (seed_h & 4) == 0 {
                (Material::StormRoof, [0.46, 0.52, 0.60])
            } else {
                (Material::Timber, [0.76, 0.68, 0.58])
            };
            push_if_in_node(
                pos,
                z + stone_h * 2.0 - 0.35 + gable_h * 0.85,
                Quat::from_rotation_z(yaw),
                Vec3::new(lx * 0.90, ly * 0.86, gable_h),
                Shape::GableHouse,
                roof_mat,
                roof_tint,
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
        }
    }
}

/// Strict buildability gate for procedural city/village dwellings and perimeter walls:
/// blocks submerged coastal beds, low-tide shorelines (`< 2.5 m`), water cells, and chasms!
#[inline]
fn is_buildable_city_spot(g: &GeoSample, final_z: f32) -> bool {
    g.height >= 2.5
        && final_z >= 2.5
        && !g.is_water
        && !g.ground.is_water()
        && g.ground != Ground::ChasmRock
        && g.chasm <= 0.25
}

#[allow(clippy::too_many_arguments)]
fn emit_city<F>(
    world: &WorldPack,
    site: &SiteInfo,
    style: ArchStyle,
    has_hero_spot_core: bool,
    spots: &[&SpotOverride],
    node: EmitArea,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    let r = site.radius_m as f64;
    let is_capital = site.kind == SettlementKind::Capital;
    let is_town = site.kind == SettlementKind::Town;
    let is_yeddaw =
        site.nation_id == 16 && site.pos.distance_squared(YEDDAW_CENTER) < 5_000.0 * 5_000.0;
    let is_rathalas = site.pos.distance_squared(RATHALAS_CENTER) < 5_000.0 * 5_000.0;
    let is_kasitor = site.pos.distance_squared(KASITOR_CENTER) < 5_000.0 * 5_000.0;
    let is_narak = site.pos.distance_squared(NARAK_CENTER) < 5_000.0 * 5_000.0;
    let is_shallow_crypts = site.pos.distance_squared(SHALLOW_CRYPTS_CENTER) < 5_000.0 * 5_000.0;

    // 1. Macro Citadel / Civic Center (visible from LOD 5..12!).
    let core_scale = if is_capital {
        1.5
    } else if is_town {
        0.75
    } else {
        1.1
    };
    let core_half = (46.0 * core_scale, 36.0 * core_scale);
    let core_seat = (!has_hero_spot_core && !is_yeddaw && !is_rathalas && node.lod >= 5)
        .then(|| seat(final_height, site.pos, core_half, 0.0, 0.16))
        .flatten();
    if let Some(at) = core_seat {
        let z = at.z;
        emit_foundation(
            site.pos, at, core_half, 0.0, style, 5, node.lod, origin, max_xy, out,
        );
        let scale = core_scale;
        match style {
            ArchStyle::Makabak | ArchStyle::Iriali => {
                let dome_tint = if style == ArchStyle::Iriali {
                    [1.14, 0.92, 0.44]
                } else {
                    [1.05, 0.92, 0.72]
                };
                push_if_in_node(
                    site.pos,
                    z + 14.0 * scale,
                    Quat::IDENTITY,
                    Vec3::new(42.0 * scale, 36.0 * scale, 14.0 * scale),
                    Shape::SteppedTier,
                    Material::PaleLimestone,
                    site.arch_tint,
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                push_if_in_node(
                    site.pos,
                    z + 36.0 * scale,
                    Quat::IDENTITY,
                    Vec3::new(26.0 * scale, 26.0 * scale, 18.0 * scale),
                    Shape::Dome,
                    Material::Bronze,
                    dome_tint,
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
            ArchStyle::Kharbranth => {
                push_if_in_node(
                    site.pos,
                    z + 14.0 * scale,
                    Quat::IDENTITY,
                    Vec3::new(40.0 * scale, 32.0 * scale, 14.0 * scale),
                    Shape::Box,
                    Material::PaleLimestone,
                    [0.96, 0.94, 0.90],
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                push_if_in_node(
                    site.pos,
                    z + 32.0 * scale,
                    Quat::IDENTITY,
                    Vec3::new(24.0 * scale, 24.0 * scale, 11.0 * scale),
                    Shape::Dome,
                    Material::Bronze,
                    [0.92, 0.80, 0.58],
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
            ArchStyle::Thaylen => {
                push_if_in_node(
                    site.pos,
                    z + 12.0 * scale,
                    Quat::IDENTITY,
                    Vec3::new(42.0 * scale, 30.0 * scale, 12.0 * scale),
                    Shape::SteppedTier,
                    Material::PaleLimestone,
                    [0.84, 0.86, 0.88],
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                push_if_in_node(
                    site.pos,
                    z + 32.0 * scale,
                    Quat::IDENTITY,
                    Vec3::new(30.0 * scale, 22.0 * scale, 14.0 * scale),
                    Shape::GableHouse,
                    Material::StormRoof,
                    [0.48, 0.54, 0.62],
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
            ArchStyle::Reshi => {
                push_if_in_node(
                    site.pos,
                    z + 2.5,
                    Quat::IDENTITY,
                    Vec3::new(34.0 * scale, 24.0 * scale, 3.0),
                    Shape::Box,
                    Material::Timber,
                    [0.82, 0.72, 0.58],
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                push_if_in_node(
                    site.pos,
                    z + 12.0 * scale,
                    Quat::IDENTITY,
                    Vec3::new(28.0 * scale, 18.0 * scale, 9.0 * scale),
                    Shape::GableHouse,
                    Material::Canvas,
                    [0.92, 0.68, 0.40],
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
            ArchStyle::Shin => {
                // Tall painted clay & timber Shinovar civic hall (never dark stone bunker!).
                push_if_in_node(
                    site.pos,
                    z + 14.0 * scale,
                    Quat::IDENTITY,
                    Vec3::new(32.0 * scale, 22.0 * scale, 14.0 * scale),
                    Shape::GableHouse,
                    Material::OchrePlaster,
                    [0.90, 0.72, 0.52],
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
            _ => {
                push_if_in_node(
                    site.pos,
                    z + 18.0 * scale,
                    Quat::IDENTITY,
                    Vec3::new(46.0 * scale, 34.0 * scale, 18.0 * scale),
                    Shape::SteppedTier,
                    Material::DarkAshlar,
                    site.arch_tint,
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                push_if_in_node(
                    site.pos + DVec2::new(8.0 * scale as f64, 0.0),
                    z + 42.0 * scale,
                    Quat::IDENTITY,
                    Vec3::new(28.0 * scale, 20.0 * scale, 14.0 * scale),
                    Shape::StormWedge,
                    Material::PaleLimestone,
                    site.arch_tint,
                    5,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
    }

    // 2. Concentric Perimeter Storm-Walls & Bastion Towers (visible from LOD 6..12!).
    //    Suppressed for sheltered/open-coast styles & bespoke hero spots (Kharbranth cliff-bowl,
    //    Reshi pavilions, Shinovar soil cities, Yeddaw wall-less trench plain, Rathalas horseshoe rim,
    //    Kasitor open bay, Narak 4-plateau chasms, Thaylen & Shallow Crypts authored harbor walls).
    let emit_ring_wall = !(is_yeddaw
        || is_rathalas
        || is_kasitor
        || is_narak
        || (is_shallow_crypts && has_hero_spot_core)
        || matches!(
            style,
            ArchStyle::Kharbranth | ArchStyle::Reshi | ArchStyle::Shin | ArchStyle::Purelake
        )
        || (style == ArchStyle::Thaylen && has_hero_spot_core));

    if emit_ring_wall && node.lod >= 6 {
        let wall_r = r * 0.74;
        let segments: usize = if is_capital {
            24
        } else if is_town {
            12
        } else {
            16
        };
        let wall_h = if is_town { 5.5 } else { 8.5 };
        let wall_mat = if matches!(style, ArchStyle::Iriali | ArchStyle::Makabak) {
            Material::PaleLimestone
        } else {
            Material::DarkAshlar
        };
        let on_ring =
            |i: f64| site.pos + DVec2::from_angle(i * TAU as f64 / segments as f64) * wall_r;
        let buildable = |p: DVec2, z: f32| is_buildable_city_spot(&geo_sample(world, p), z);
        for i in 0..segments {
            // Leave cardinal gateways open!
            if i % (segments / 4).max(1) == 0 {
                continue;
            }
            emit_draped_wall(
                on_ring(i as f64 + 0.04),
                on_ring(i as f64 + 0.96),
                wall_h * 2.0 - 0.8,
                3.2,
                64.0,
                wall_mat,
                site.arch_tint,
                6,
                node.lod,
                origin,
                max_xy,
                final_height,
                buildable,
                out,
            );
            // Bastion tower at every second segment.
            let tp = on_ring(i as f64);
            if i % 2 == 1 && node.contains(tp) {
                let Some(at) = seat(final_height, tp, (6.5, 5.8), 0.0, 0.5) else {
                    continue;
                };
                if buildable(tp, at.z) {
                    let (top, bottom) = (at.z + wall_h * 2.7 - 0.8, at.lo - 1.0);
                    push_if_in_node(
                        tp,
                        (top + bottom) * 0.5,
                        Quat::IDENTITY,
                        Vec3::new(6.5, 5.8, (top - bottom) * 0.5),
                        Shape::Cylinder,
                        Material::CremStone,
                        site.arch_tint,
                        6,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                }
            }
        }
    }

    // 2b. Babatharnam / Marabethia (`region_id == 11`) public circular stone intersection debate plinths!
    if site.nation_id == 11 && node.lod >= 9 {
        let plinth_dists = [140.0_f64, 280.0, 440.0];
        let dirs = [
            DVec2::new(1.0, 0.0),
            DVec2::new(-1.0, 0.0),
            DVec2::new(0.0, 1.0),
            DVec2::new(0.0, -1.0),
        ];
        for &d_m in &plinth_dists {
            if d_m > r * 0.72 {
                continue;
            }
            for &dir in &dirs {
                let pp = site.pos + dir * d_m;
                if pp.x < origin.x - 4.0
                    || pp.x > max_xy.x + 4.0
                    || pp.y < origin.y - 4.0
                    || pp.y > max_xy.y + 4.0
                {
                    continue;
                }
                let pz = final_height(pp);
                if pz <= SEA_LEVEL_M + 1.0 {
                    continue;
                }
                emit_debate_plinth(pp, pz, node.lod, origin, max_xy, out);
            }
        }
    }

    // 2c. Shinovar wooden plank paving strips along main urban avenues (Sacred Stone taboo!).
    if style == ArchStyle::Shin && node.lod >= 10 {
        let plank_span = (r * 0.65).min(420.0);
        let step_m = 28.0_f64;
        let count_dir = (plank_span / step_m).floor() as i32;
        for axis in 0..2 {
            for k in -count_dir..=count_dir {
                if k == 0 {
                    continue;
                }
                let offset = k as f64 * step_m;
                let pp = if axis == 0 {
                    site.pos + DVec2::new(offset, 0.0)
                } else {
                    site.pos + DVec2::new(0.0, offset)
                };
                if pp.x < origin.x - 16.0
                    || pp.x > max_xy.x + 16.0
                    || pp.y < origin.y - 16.0
                    || pp.y > max_xy.y + 16.0
                {
                    continue;
                }
                let pz = final_height(pp);
                if pz <= SEA_LEVEL_M + 0.5 {
                    continue;
                }
                let rot = if axis == 0 {
                    Quat::IDENTITY
                } else {
                    Quat::from_rotation_z(FRAC_PI_2)
                };
                push_if_in_node(
                    pp,
                    pz + 0.08,
                    rot,
                    Vec3::new(13.2, 4.2, 0.14),
                    Shape::Box,
                    Material::Timber,
                    [0.78, 0.68, 0.54],
                    10,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
    }

    // 3. Urban District Blocks (LOD >= 8 for major civic blocks, LOD >= 9 for full quarters!).
    if node.lod < 8 {
        return;
    }

    let block_m = if is_yeddaw { 26.0 } else { 38.0 };
    let build_r = if is_yeddaw { 1_360.0 } else { r * 0.86 };
    let bmin = (site.pos - DVec2::splat(build_r)).max(origin - DVec2::splat(BUILDING_REACH_M));
    let bmax = (site.pos + DVec2::splat(build_r)).min(max_xy + DVec2::splat(BUILDING_REACH_M));
    if bmin.x >= bmax.x || bmin.y >= bmax.y {
        return;
    }

    let ix0 = (bmin.x / block_m).floor() as i64;
    let iy0 = (bmin.y / block_m).floor() as i64;
    let ix1 = (bmax.x / block_m).floor() as i64;
    let iy1 = (bmax.y / block_m).floor() as i64;

    // Trench depth below the natural plain.
    let plain_z = |p: DVec2| {
        land(world).base().map_or(site.base_z, |b| {
            b.height(p, crate::geology::GROUND_TRUTH_CELL_M)
        })
    };

    for iy in iy0..=iy1 {
        for ix in ix0..=ix1 {
            let h = hash2(site.seed as u64 ^ 0xC170_0001, ix, iy);
            let h2 = splitmix64(h);
            let h3 = splitmix64(h2);
            let wp = DVec2::new(
                (ix as f64 + 0.22 + 0.56 * u64_to_f32(h2) as f64) * block_m,
                (iy as f64 + 0.22 + 0.56 * u64_to_f32(h3) as f64) * block_m,
            );
            if (wp - origin).min_element() < -BUILDING_REACH_M
                || (wp - max_xy).max_element() >= BUILDING_REACH_M
            {
                continue;
            }
            let rel = wp - site.pos;
            let dist = rel.length();

            // Special Yeddaw subterranean spiral trench architecture (*Edgedancer*):
            // Suppress ALL flat plain-top urban towers & clutter; emit painted rock-cut wall
            // columns, timber stilt stalls, and glowing Stormlight canyon slots strictly INSIDE/ALONG
            // the carved spiral trenches (where terrain drops >= 5.0 m below the flat surrounding plain)!
            if is_yeddaw {
                if dist < 165.0 || dist > build_r || node.lod < 9 {
                    continue;
                }
                let g = geo_sample(world, wp);
                if g.is_water
                    || g.ground.is_water()
                    || matches!(g.ground, Ground::Farmland | Ground::SteppeSoil)
                {
                    continue;
                }
                let z = final_height(wp);
                let depth = plain_z(wp) - z;
                if depth < 5.0 {
                    continue; // Keep flat inter-trench plain tops 100% clear for treb-grain farming!
                }
                const YEDDAW_TINTS: [[f32; 3]; 4] = [
                    [0.92, 0.56, 0.40], // warm terracotta
                    [0.94, 0.78, 0.44], // golden ochre
                    [0.46, 0.72, 0.70], // muted Tashikki teal
                    [0.94, 0.90, 0.80], // sunlit cream
                ];
                let yt = YEDDAW_TINTS[(h as usize >> 3) % YEDDAW_TINTS.len()];
                if depth < 11.0 {
                    // Painted rock-cut facade column hugging the sheer trench wall!
                    push_if_in_node(
                        wp,
                        z + 4.0,
                        Quat::from_rotation_z((h & 3) as f32 * FRAC_PI_2),
                        Vec3::new(3.0, 2.2, 4.6),
                        Shape::Box,
                        Material::OchrePlaster,
                        yt,
                        9,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                    // Glowing StormlightGlass lantern slit shining upward out of the trench!
                    if node.lod >= 10 && (h & 3) == 0 {
                        let lantern_tint = if (h & 4) == 0 {
                            [1.0, 0.76, 0.38] // warm topaz/garnet sphere glow
                        } else {
                            [0.72, 0.92, 1.25] // cool sapphire sphere glow
                        };
                        push_if_in_node(
                            wp,
                            z + 6.2,
                            Quat::IDENTITY,
                            Vec3::new(1.4, 1.4, 0.85),
                            Shape::Box,
                            Material::StormlightGlass,
                            lantern_tint,
                            10,
                            node.lod,
                            origin,
                            max_xy,
                            out,
                        );
                    }
                } else {
                    // Flood-stilt timber market stall & canvas awning down on the trench floor!
                    push_if_in_node(
                        wp,
                        z + 1.35,
                        Quat::from_rotation_z(u64_to_f32(h2) * PI),
                        Vec3::new(3.6, 2.5, 0.25),
                        Shape::Box,
                        Material::Timber,
                        [0.80, 0.70, 0.56],
                        9,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                    push_if_in_node(
                        wp,
                        z + 3.0,
                        Quat::from_rotation_z(u64_to_f32(h2) * PI),
                        Vec3::new(3.4, 2.3, 1.45),
                        Shape::GableHouse,
                        Material::Canvas,
                        yt,
                        9,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                }
                continue;
            }

            // Leave central plaza + wide cardinal royal avenues open!
            if dist < 120.0 || dist > build_r {
                continue;
            }
            if rel.x.abs() < 24.0 || rel.y.abs() < 24.0 {
                continue;
            }
            // Kasitor: never spawn city buildings out in the carved NW Cusicesh harbor bay!
            if is_kasitor && in_kasitor_nw_bay(wp) {
                continue;
            }
            // Rathalas: leave the carved V-shaped canyon interior clear for authored cliff tiers & bridges!
            if is_rathalas && dist < 950.0 && rel.y.abs() < 155.0 && rel.x < 610.0 {
                continue;
            }
            // Makabak Imperial Capital (Azimir): 8-ray star + orthogonal avenues!
            if style == ArchStyle::Makabak
                && is_capital
                && ((rel.x - rel.y).abs() < 20.0 || (rel.x + rel.y).abs() < 20.0)
            {
                continue;
            }
            // Keep procedural filler buildings strictly outside authored hero palace/plaza
            // enclosures and every authored SpotOverride solid footprint!
            let hits_hero = spots.iter().any(|sp| {
                let hero_plaza_r = (sp.radius_m as f64 * 0.30).clamp(160.0, 480.0);
                if wp.distance(sp.center) < hero_plaza_r {
                    return true;
                }
                sp.solids.iter().any(|s| {
                    let sx = sp.center.x + s.pos.x as f64;
                    let sy = sp.center.y + s.pos.y as f64;
                    let pad = s.half.x.max(s.half.y) as f64 + 26.0;
                    (wp.x - sx).abs() < pad && (wp.y - sy).abs() < pad
                })
            });
            if hits_hero {
                continue;
            }
            // Density drops gently toward outer suburbs.
            let norm = (dist / build_r) as f32;
            if u64_to_f32(h) > (0.86 - norm * 0.42) {
                continue;
            }

            let g = geo_sample(world, wp);
            if !is_buildable_city_spot(&g, g.height) {
                continue;
            }
            let scale = if norm < 0.35 {
                1.70
            } else if norm < 0.65 {
                1.30
            } else {
                0.98
            };
            // One inner-city block in four stays visible at LOD 8 range (the density of a 76 m grid).
            let min_lod = if scale > 1.3 && (h >> 8) & 3 == 0 {
                8
            } else {
                9
            };

            // Kharbranth City of Bells: scatter slender stone bell towers with bronze belfries!
            if style == ArchStyle::Kharbranth && (h & 15) == 0 {
                let tower_h = 15.0 + 7.0 * u64_to_f32(h2);
                let Some(at) = seat(final_height, wp, (3.2, 2.8), 0.0, 0.6) else {
                    continue;
                };
                let z = at.lo;
                push_if_in_node(
                    wp,
                    z + tower_h * 0.5 - 1.5,
                    Quat::IDENTITY,
                    Vec3::new(3.2, 2.8, tower_h * 0.5 + 1.2),
                    Shape::Cylinder,
                    Material::PaleLimestone,
                    [0.94, 0.90, 0.84],
                    min_lod,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                push_if_in_node(
                    wp,
                    z + tower_h + 0.8,
                    Quat::IDENTITY,
                    Vec3::new(3.1, 3.1, 2.2),
                    Shape::Dome,
                    Material::Bronze,
                    [0.96, 0.82, 0.52],
                    min_lod,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                continue;
            }

            // Thaylenah merchant quarters: tuck protective low stone ward storm-wall along the
            // seaward/windward edge of clustered merchant blocks!
            if style == ArchStyle::Thaylen && node.lod >= 9 && (h & 7) == 0 {
                let z = final_height(wp + DVec2::new(11.5, 0.0));
                push_if_in_node(
                    wp + DVec2::new(11.5, 0.0),
                    z + 2.2 - 1.2,
                    Quat::IDENTITY,
                    Vec3::new(1.1, 10.5, 3.4),
                    Shape::Box,
                    Material::DarkAshlar,
                    [0.72, 0.74, 0.78],
                    9,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }

            emit_seated_dwelling(
                wp,
                scale,
                style,
                site.arch_tint,
                h3,
                min_lod,
                node.lod,
                origin,
                max_xy,
                final_height,
                out,
            );
        }
    }
}

/// Small circular pale-limestone intersection debate plinth (Babatharnam / Marabethia tradition).
#[allow(clippy::too_many_arguments)]
fn emit_debate_plinth(
    pos: DVec2,
    z: f32,
    node_lod: u8,
    origin: DVec2,
    max_xy: DVec2,
    out: &mut Vec<Solid>,
) {
    push_if_in_node(
        pos,
        z + 0.55,
        Quat::IDENTITY,
        Vec3::new(2.3, 2.1, 0.65),
        Shape::Cylinder,
        Material::PaleLimestone,
        [0.92, 0.88, 0.80],
        9,
        node_lod,
        origin,
        max_xy,
        out,
    );
    push_if_in_node(
        pos,
        z + 1.45,
        Quat::IDENTITY,
        Vec3::new(1.5, 1.4, 0.50),
        Shape::Cylinder,
        Material::PaleLimestone,
        [0.96, 0.93, 0.86],
        9,
        node_lod,
        origin,
        max_xy,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
fn emit_warcamp<F>(
    world: &WorldPack,
    site: &SiteInfo,
    has_hero_spot_core: bool,
    spots: &[&SpotOverride],
    node: EmitArea,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    let r = site.radius_m as f64;

    // 1. Highprince Command Keep & Storm Bunker (LOD >= 6).
    let keep = (!has_hero_spot_core && node.lod >= 6)
        .then(|| seat(final_height, site.pos, (32.0, 24.0), 0.0, 0.16))
        .flatten();
    if let Some(at) = keep {
        let z = at.z;
        emit_foundation(
            site.pos,
            at,
            (32.0, 24.0),
            0.0,
            ArchStyle::Vorin,
            6,
            node.lod,
            origin,
            max_xy,
            out,
        );
        push_if_in_node(
            site.pos,
            z + 11.0,
            Quat::IDENTITY,
            Vec3::new(32.0, 24.0, 11.0),
            Shape::SteppedTier,
            Material::DarkAshlar,
            [0.84, 0.84, 0.88],
            6,
            node.lod,
            origin,
            max_xy,
            out,
        );
        push_if_in_node(
            site.pos + DVec2::new(6.0, 0.0),
            z + 25.0,
            Quat::IDENTITY,
            Vec3::new(20.0, 14.0, 7.5),
            Shape::StormWedge,
            Material::CremStone,
            site.arch_tint,
            6,
            node.lod,
            origin,
            max_xy,
            out,
        );
    }

    // 1b. Glowing StormlightGlass window slits & watchtower beacons on authored Warcamp keeps/barracks/towers
    //     + Stormlight lantern posts lining the main east-west parade avenue (LOD >= 7)!
    if node.lod >= 7 {
        for sp in spots {
            if sp.center.distance(site.pos) > r * 1.1 {
                continue;
            }
            for s in &sp.solids {
                let sx = sp.center.x + s.pos.x as f64;
                let sy = sp.center.y + s.pos.y as f64;
                let pad = s.half.x.max(s.half.y) as f64 + 8.0;
                if sx + pad < origin.x
                    || sx - pad > max_xy.x
                    || sy + pad < origin.y
                    || sy - pad > max_xy.y
                {
                    continue;
                }
                let base_z = final_height(DVec2::new(sx, sy));
                let center_z = base_z + s.pos.z;
                // Authored StormWedge keep & stone barracks (skip giant 240 m east palisade wall!):
                if s.shape == Shape::StormWedge && s.half.x >= 20.0 && s.half.y <= 60.0 {
                    let cols: i32 = if s.half.y >= 28.0 { 4 } else { 2 };
                    let floors: i32 = if s.half.z >= 12.0 { 2 } else { 1 };
                    let span_y = (s.half.y * 0.72) as f64;
                    for fl in 0..floors {
                        let wz = center_z - s.half.z * 0.25 + fl as f32 * (s.half.z * 0.62);
                        for ci in 0..cols {
                            let frac = if cols == 1 {
                                0.0
                            } else {
                                (ci as f64 / (cols - 1) as f64) * 2.0 - 1.0
                            };
                            let wy = sy + frac * span_y;
                            // Sheltered west-facing (-X) blazing Stormlight window slit!
                            push_if_in_node(
                                DVec2::new(sx - s.half.x as f64 - 0.18, wy),
                                wz,
                                Quat::IDENTITY,
                                Vec3::new(0.45, 2.1, 1.35),
                                Shape::Box,
                                Material::StormlightGlass,
                                [0.76, 0.96, 1.42],
                                7,
                                node.lod,
                                origin,
                                max_xy,
                                out,
                            );
                        }
                    }
                    // Side-flank Stormlight window slits on Dalinar's Command Fortress (visible from parade road!).
                    if s.half.z >= 12.0 {
                        for side_y in [-1.0f64, 1.0f64] {
                            for dx_i in [-28.0f64, -10.0, 8.0] {
                                push_if_in_node(
                                    DVec2::new(sx + dx_i, sy + side_y * (s.half.y as f64 + 0.18)),
                                    center_z - 1.5,
                                    Quat::IDENTITY,
                                    Vec3::new(2.2, 0.45, 1.45),
                                    Shape::Box,
                                    Material::StormlightGlass,
                                    [0.76, 0.96, 1.42],
                                    7,
                                    node.lod,
                                    origin,
                                    max_xy,
                                    out,
                                );
                            }
                        }
                    }
                } else if s.shape == Shape::Cylinder && s.half.z >= 12.0 {
                    // Glowing Stormlight watch-beacon lantern ring atop every corner watchtower!
                    push_if_in_node(
                        DVec2::new(sx, sy),
                        center_z + s.half.z + 1.2,
                        Quat::IDENTITY,
                        Vec3::new(s.half.y * 0.58, s.half.y * 0.52, 1.6),
                        Shape::Cylinder,
                        Material::StormlightGlass,
                        [0.78, 0.98, 1.45],
                        7,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                }
            }
        }

        // Stormlight lantern posts lining the central east-west parade avenue (`rel.y = ±18 m`).
        if node.lod >= 8 {
            for k in -6i32..=6 {
                let lx = site.pos.x + k as f64 * 42.0;
                if lx < origin.x - 4.0 || lx > max_xy.x + 4.0 {
                    continue;
                }
                for side_y in [-18.5f64, 18.5f64] {
                    let ly = site.pos.y + side_y;
                    if ly < origin.y - 4.0 || ly > max_xy.y + 4.0 {
                        continue;
                    }
                    let lp = DVec2::new(lx, ly);
                    let lz = final_height(lp);
                    // Dark ashlar storm-lantern pillar.
                    push_if_in_node(
                        lp,
                        lz + 2.4,
                        Quat::IDENTITY,
                        Vec3::new(0.45, 0.40, 2.5),
                        Shape::Cylinder,
                        Material::DarkAshlar,
                        [0.76, 0.76, 0.80],
                        8,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                    // Blazing sapphire StormlightGlass sphere-lantern atop the post!
                    push_if_in_node(
                        lp,
                        lz + 5.2,
                        Quat::IDENTITY,
                        Vec3::new(0.68, 0.62, 0.78),
                        Shape::Cylinder,
                        Material::StormlightGlass,
                        [0.78, 0.98, 1.45],
                        8,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                }
            }
        }
    }

    // 2. Concentric Palisade Wall + Watchtowers (LOD >= 6).
    if node.lod >= 6 {
        let wall_r = r * 0.82;
        let segments = 20usize;
        let on_ring =
            |i: f64| site.pos + DVec2::from_angle(i * TAU as f64 / segments as f64) * wall_r;
        for i in 0..segments {
            if i == 0 || i == 10 {
                continue; // East chasm-march gate & West supply gate!
            }
            emit_draped_wall(
                on_ring(i as f64 + 0.05),
                on_ring(i as f64 + 0.95),
                9.0,
                2.2,
                48.0,
                Material::Timber,
                [0.78, 0.72, 0.64],
                6,
                node.lod,
                origin,
                max_xy,
                final_height,
                |p, _| {
                    let g = geo_sample(world, p);
                    !g.is_water && g.chasm < 0.14
                },
                out,
            );
            if i % 2 == 0 {
                let tang = i as f64 * (TAU as f64 / segments as f64);
                let tp = site.pos + DVec2::new(tang.cos() * wall_r, tang.sin() * wall_r);
                let tz = final_height(tp);
                push_if_in_node(
                    tp,
                    tz + 7.5,
                    Quat::IDENTITY,
                    Vec3::new(4.2, 3.6, 8.0),
                    Shape::Cylinder,
                    Material::DarkAshlar,
                    [0.82, 0.82, 0.85],
                    7,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                // Glowing sapphire Stormlight watch-beacon atop each perimeter watchtower!
                push_if_in_node(
                    tp,
                    tz + 16.0,
                    Quat::IDENTITY,
                    Vec3::new(1.8, 1.6, 0.95),
                    Shape::Cylinder,
                    Material::StormlightGlass,
                    [0.78, 0.98, 1.45],
                    7,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
    }

    // 3. Ordered Military Rows of Stone Barracks & Colored Highprince Canvas Tents (LOD >= 8).
    if node.lod >= 8 {
        let cell_m = 28.0;
        let build_r = r * 0.76;
        let bmin = (site.pos - DVec2::splat(build_r)).max(origin - DVec2::splat(BUILDING_REACH_M));
        let bmax = (site.pos + DVec2::splat(build_r)).min(max_xy + DVec2::splat(BUILDING_REACH_M));

        // Authentic linear-RGB Vorin Highprince banner hues:
        // Kholin cobalt blue, Sadeas forest green, Aladar deep crimson, Sebarial rich gold, weathered tan.
        const HIGHPRINCE_TINTS: [[f32; 3]; 5] = [
            [0.06, 0.15, 0.48], // Kholin cobalt
            [0.07, 0.24, 0.09], // Sadeas slate-green
            [0.44, 0.06, 0.05], // Aladar deep crimson
            [0.54, 0.36, 0.08], // Sebarial gold
            [0.62, 0.56, 0.46], // Weathered canvas tan
        ];

        if bmin.x < bmax.x && bmin.y < bmax.y {
            let ix0 = (bmin.x / cell_m).floor() as i64;
            let iy0 = (bmin.y / cell_m).floor() as i64;
            let ix1 = (bmax.x / cell_m).floor() as i64;
            let iy1 = (bmax.y / cell_m).floor() as i64;

            for iy in iy0..=iy1 {
                for ix in ix0..=ix1 {
                    let wp = DVec2::new((ix as f64 + 0.5) * cell_m, (iy as f64 + 0.5) * cell_m);
                    if (wp - origin).min_element() < -BUILDING_REACH_M
                        || (wp - max_xy).max_element() >= BUILDING_REACH_M
                    {
                        continue;
                    }
                    let rel = wp - site.pos;
                    let dist = rel.length();
                    if dist < 68.0 || dist > build_r {
                        continue;
                    }
                    // Keep main east-west parade road & north-south drill avenue clear!
                    if rel.y.abs() < 20.0 || rel.x.abs() < 16.0 {
                        continue;
                    }
                    // Keep clear of authored Warcamp SpotOverride hero buildings/palisades!
                    let hits_spot_solid = spots.iter().any(|sp| {
                        sp.solids.iter().any(|s| {
                            let sx = sp.center.x + s.pos.x as f64;
                            let sy = sp.center.y + s.pos.y as f64;
                            let pad = s.half.x.max(s.half.y) as f64 + 14.0;
                            (wp.x - sx).abs() < pad && (wp.y - sy).abs() < pad
                        })
                    });
                    if hits_spot_solid {
                        continue;
                    }
                    let h = hash2(site.seed as u64 ^ 0xCA49_0001, ix, iy);
                    let roll = u64_to_f32(h);
                    if roll > 0.78 {
                        continue;
                    }
                    let g = geo_sample(world, wp);
                    if g.is_water || g.chasm > 0.14 {
                        continue;
                    }
                    let barracks = roll < 0.44;
                    let half = if barracks { (9.5, 4.6) } else { (6.2, 6.2) };
                    if let Some(at) = seat(final_height, wp, half, 0.0, 0.22) {
                        let z = at.z;
                        if barracks || node.lod >= 9 {
                            emit_foundation(
                                wp,
                                at,
                                half,
                                0.0,
                                ArchStyle::Vorin,
                                9,
                                node.lod,
                                origin,
                                max_xy,
                                out,
                            );
                        }
                        if barracks {
                            // East-sloped storm barracks (one in four visible at LOD 8 range)!
                            let min_lod = if (h >> 8) & 3 == 0 { 8 } else { 9 };
                            push_if_in_node(
                                wp,
                                z + 3.2,
                                Quat::IDENTITY,
                                Vec3::new(9.5, 4.6, 3.6),
                                Shape::StormWedge,
                                Material::CremStone,
                                [0.86, 0.82, 0.76],
                                min_lod,
                                node.lod,
                                origin,
                                max_xy,
                                out,
                            );
                            // Sheltered west-facing (-X) glowing Stormlight window slits!
                            if node.lod >= 9 {
                                for dy_w in [-2.0f64, 2.0f64] {
                                    push_if_in_node(
                                        wp + DVec2::new(-9.55, dy_w),
                                        z + 3.4,
                                        Quat::IDENTITY,
                                        Vec3::new(0.28, 0.88, 0.56),
                                        Shape::Box,
                                        Material::StormlightGlass,
                                        [0.76, 0.96, 1.42],
                                        9,
                                        node.lod,
                                        origin,
                                        max_xy,
                                        out,
                                    );
                                }
                            }
                        } else if node.lod >= 9 {
                            // Highprince Canvas pavilion tents organized by camp quadrant!
                            let sector = ((rel.x >= 0.0) as usize) + 2 * ((rel.y >= 0.0) as usize);
                            let tint = if (h & 3) == 0 {
                                [0.68, 0.62, 0.52] // weathered natural canvas
                            } else {
                                HIGHPRINCE_TINTS[sector % HIGHPRINCE_TINTS.len()]
                            };
                            push_if_in_node(
                                wp,
                                z + 2.4,
                                Quat::from_rotation_z(if (h & 1) == 0 { 0.0 } else { FRAC_PI_2 }),
                                Vec3::new(6.2, 4.2, 2.8),
                                Shape::GableHouse,
                                Material::Canvas,
                                tint,
                                9,
                                node.lod,
                                origin,
                                max_xy,
                                out,
                            );
                        }
                    }
                }
            }
        }
    }
}

/// A capped stone storm-water cistern standing on the ground, with a chute on the stormward side.
#[allow(clippy::too_many_arguments)]
fn emit_stone_cistern<F>(
    cis_pos: DVec2,
    cis_r: f32,
    min_lod: u8,
    node_lod: u8,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    if node_lod < min_lod {
        return;
    }
    let pad = cis_r as f64 + 4.0;
    if cis_pos.x + pad < origin.x
        || cis_pos.x - pad > max_xy.x
        || cis_pos.y + pad < origin.y
        || cis_pos.y - pad > max_xy.y
    {
        return;
    }

    let r = cis_r;
    let Some(at) = seat(final_height, cis_pos, (r * 0.75, r * 0.75), 0.0, 0.2) else {
        return;
    };
    let rise = if r > 4.0 { 1.1 } else { 0.8 };
    let (material, lip) = if r > 4.0 {
        (Material::DarkAshlar, 0.35)
    } else {
        (Material::FieldStone, 0.2)
    };
    // Drum down to the lowest ground, and a slightly wider cap stone.
    let (top, bottom) = (at.z + rise, at.lo - 0.6);
    for (z, half, material) in [
        (
            (top + bottom) * 0.5,
            Vec3::new(r, r, (top - bottom) * 0.5),
            material,
        ),
        (
            top + 0.12,
            Vec3::new(r + lip, r + lip, 0.2),
            Material::CremStone,
        ),
    ] {
        push_if_in_node(
            cis_pos,
            z,
            Quat::IDENTITY,
            half,
            Shape::Cylinder,
            material,
            [0.84, 0.84, 0.82],
            min_lod,
            node_lod,
            origin,
            max_xy,
            out,
        );
    }
    // Eastern chute that leads storm runoff inside.
    push_if_in_node(
        cis_pos + DVec2::new(r as f64 + 1.35, 0.0),
        at.z + rise * 0.35,
        Quat::IDENTITY,
        Vec3::new(1.5, 1.0, rise * 0.75),
        Shape::StormWedge,
        Material::CremStone,
        [0.88, 0.86, 0.82],
        min_lod,
        node_lod,
        origin,
        max_xy,
        out,
    );
}

/// Check that `wp` (and a dry bank margin `margin_m`) sits strictly on dry, safe ground
/// (`height >= 2.5 m`, non-water, non-`ChasmRock`, `wetness < 0.90`).
#[inline]
fn is_dry_buildable_site(world: &WorldPack, wp: DVec2, margin_m: f64) -> bool {
    let g0 = geo_sample(world, wp);
    if g0.height < 2.5
        || g0.is_water
        || g0.ground.is_water()
        || g0.ground == Ground::ChasmRock
        || g0.chasm > 0.14
        || g0.wetness >= 0.90
    {
        return false;
    }
    for off in [
        DVec2::new(margin_m, 0.0),
        DVec2::new(-margin_m, 0.0),
        DVec2::new(0.0, margin_m),
        DVec2::new(0.0, -margin_m),
    ] {
        let g = geo_sample(world, wp + off);
        if g.height < 1.8
            || g.is_water
            || g.ground.is_water()
            || g.ground == Ground::ChasmRock
            || g.chasm > 0.14
            || g.wetness >= 0.94
        {
            return false;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn emit_village<F>(
    world: &WorldPack,
    site: &SiteInfo,
    style: ArchStyle,
    node: EmitArea,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    if node.lod < 8 {
        return;
    }

    // Central village storm-bunker / meeting hall (visible from LOD 8), strictly on dry ground!
    let hall_pos = site.pos + DVec2::new(14.0, 8.0);
    if hall_pos.x >= origin.x - 12.0
        && hall_pos.x <= max_xy.x + 12.0
        && hall_pos.y >= origin.y - 12.0
        && hall_pos.y <= max_xy.y + 12.0
        && is_dry_buildable_site(world, hall_pos, 12.0)
    {
        emit_seated_dwelling(
            hall_pos,
            1.55,
            style,
            site.arch_tint,
            site.seed as u64 ^ 0x55AA,
            8,
            node.lod,
            origin,
            max_xy,
            final_height,
            out,
        );
    }

    // 1. Curved / Angled Eastern Stone Windbreak Wall (+X crescent deflecting Highstorms!).
    //    Omitted for sheltered/mild-storm styles (Shin, Reshi, Iriali, Kharbranth, Purelake)
    //    and Horneater Peaks calderas (already shielded inside volcanic crater walls!).
    if matches!(
        style,
        ArchStyle::Vorin | ArchStyle::Makabak | ArchStyle::Thaylen
    ) && site.biome != Biome::HorneaterPeaks
        && node.lod >= 8
    {
        let wall_r = site.radius_m as f64 * 0.68;
        let seg_count = 9usize;
        let arc_span = 1.75f64; // ~100 degrees centered on +X east!
        let seg_half = (wall_r * arc_span / seg_count as f64) as f32 * 0.56;
        let wall_h = if site.kind == SettlementKind::Village {
            3.4
        } else {
            2.6
        };
        let footing_depth = 4.5f32;
        for i in 0..seg_count {
            let frac = (i as f64 + 0.5) / seg_count as f64 - 0.5;
            let ang = frac * arc_span;
            let wp = site.pos + DVec2::new(ang.cos() * wall_r, ang.sin() * wall_r);
            if wp.x < origin.x - 20.0
                || wp.x > max_xy.x + 20.0
                || wp.y < origin.y - 20.0
                || wp.y > max_xy.y + 20.0
            {
                continue;
            }
            let g_mid = geo_sample(world, wp);
            if g_mid.is_water || g_mid.wetness >= 0.92 || g_mid.slope > 0.35 {
                continue;
            }
            let tang_dir = DVec2::new(-ang.sin(), ang.cos());
            let end_a = wp - tang_dir * (seg_half as f64 * 0.9);
            let end_b = wp + tang_dir * (seg_half as f64 * 0.9);
            let z_mid = final_height(wp);
            let z_lo = z_mid.min(final_height(end_a)).min(final_height(end_b));
            let top_z = z_mid + wall_h * 2.0 - 0.45;
            let bot_z = z_lo - footing_depth;
            let half_z = ((top_z - bot_z) * 0.5).max(wall_h);
            let center_z = bot_z + half_z;

            let rot = Quat::from_rotation_z((ang + std::f64::consts::FRAC_PI_2) as f32);
            push_if_in_node(
                wp,
                center_z,
                rot,
                Vec3::new(seg_half, 1.45, half_z),
                Shape::Box,
                Material::FieldStone,
                site.arch_tint,
                8,
                node.lod,
                origin,
                max_xy,
                out,
            );
            // East-sloped stone deflector buttress on the windward (+X) face, sunk -2.5 m deep.
            if node.lod >= 9 {
                let butt_p = wp + DVec2::new(ang.cos() * 2.2, ang.sin() * 2.2);
                let bz = final_height(butt_p).min(z_lo);
                let b_half_z = wall_h * 0.78 + 1.25;
                push_if_in_node(
                    butt_p,
                    bz + b_half_z - 2.5,
                    Quat::from_rotation_z(ang as f32),
                    Vec3::new(2.1, 1.8, b_half_z),
                    Shape::StormWedge,
                    Material::DarkAshlar,
                    site.arch_tint,
                    9,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
    }

    // 1b. Babatharnam / Marabethia (`region_id == 11`) village square circular debate plinth!
    if site.nation_id == 11 && node.lod >= 9 {
        let plinth_pos = site.pos + DVec2::new(-10.0, -8.0);
        if plinth_pos.x >= origin.x - 4.0
            && plinth_pos.x <= max_xy.x + 4.0
            && plinth_pos.y >= origin.y - 4.0
            && plinth_pos.y <= max_xy.y + 4.0
            && is_dry_buildable_site(world, plinth_pos, 4.0)
        {
            let pz = final_height(plinth_pos);
            emit_debate_plinth(plinth_pos, pz, node.lod, origin, max_xy, out);
        }
    }

    // 2. Storm-water cistern (only on dry land!).
    let cis = cistern_spec(site);
    if let Some((cis_pos, cis_r)) = cis {
        let g_cis = geo_sample(world, cis_pos);
        if !g_cis.is_water && g_cis.wetness < 0.90 {
            emit_stone_cistern(
                cis_pos,
                cis_r,
                9,
                node.lod,
                origin,
                max_xy,
                final_height,
                out,
            );
        }
    }

    if node.lod < 9 {
        return;
    }

    let count = if site.kind == SettlementKind::Village {
        18
    } else if site.biome == Biome::HorneaterPeaks {
        11
    } else {
        8
    };
    let r = site.radius_m as f64 * 0.80;
    let mut prev_reshi: Option<DVec2> = None;
    for i in 0..count {
        let h = splitmix64((site.seed as u64) ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let h2 = splitmix64(h);
        let ang = (i as f64 / count as f64) * TAU as f64 + (u64_to_f32(h) as f64 - 0.5) * 0.35;
        let min_d = if site.biome == Biome::HorneaterPeaks {
            14.0
        } else {
            26.0
        };
        let dist = min_d + (r - min_d).max(8.0) * (0.25 + 0.75 * u64_to_f32(h2) as f64);
        let mut wp = site.pos + DVec2::new(ang.cos() * dist, ang.sin() * dist);
        // A crater shore is a narrow bench: two rows along it, beside the footpath.
        if let (Biome::HorneaterPeaks, Some(lane)) = (site.biome, site.lanes[0]) {
            let along = (lane.b - lane.a).normalize_or_zero();
            let u =
                (i as f64 + 0.5) / count as f64 * 2.0 - 1.0 + (u64_to_f32(h) as f64 - 0.5) * 0.06;
            let row = if i % 2 == 0 { 9.0 } else { -9.0 };
            wp = site.pos + along * (u * 66.0) + along.perp() * row;
        }
        if let Some((cis_pos, cis_r)) = cis
            && wp.distance(cis_pos) < cis_r as f64 + 12.0
        {
            continue;
        }
        // Reshi boardwalks link consecutive pavilions, so those villages are always walked in full.
        if style != ArchStyle::Reshi
            && (wp.x < origin.x - 10.0
                || wp.x > max_xy.x + 10.0
                || wp.y < origin.y - 10.0
                || wp.y > max_xy.y + 10.0)
        {
            continue;
        }
        // Never build a village dwelling inside a river channel, creek, geothermal pool, or saturated shoal!
        let dry_margin = if site.biome == Biome::HorneaterPeaks {
            7.0
        } else {
            12.0
        };
        if !is_dry_buildable_site(world, wp, dry_margin) {
            continue;
        }
        let scale = if site.biome == Biome::HorneaterPeaks {
            0.78 + 0.28 * u64_to_f32(splitmix64(h2))
        } else {
            0.85 + 0.35 * u64_to_f32(splitmix64(h2))
        };
        // Unkalaki caldera-rim villages use warm stone-and-timber gable/wedge huts!
        if site.biome == Biome::HorneaterPeaks {
            let yaw = u64_to_f32(h2) * PI;
            let half = (4.8 * scale, 3.8 * scale);
            let Some(at) = seat(final_height, wp, half, yaw, 0.60) else {
                continue;
            };
            let z = at.z;
            emit_foundation(wp, at, half, yaw, style, 9, node.lod, origin, max_xy, out);
            let mat = if (h & 1) == 0 {
                Material::Timber
            } else {
                Material::FieldStone
            };
            push_if_in_node(
                wp,
                z + 2.2 * scale - 0.6,
                Quat::from_rotation_z(yaw),
                Vec3::new(4.8 * scale, 3.8 * scale, 2.5 * scale),
                Shape::GableHouse,
                mat,
                [0.82, 0.74, 0.64],
                9,
                node.lod,
                origin,
                max_xy,
                out,
            );
            continue;
        }
        // Low shell-plate / timber boardwalks linking coastal Reshi pavilions!
        if style == ArchStyle::Reshi {
            if let Some(prev) = prev_reshi {
                let delta = wp - prev;
                let len = delta.length();
                if (8.0..44.0).contains(&len) {
                    let mid = (wp + prev) * 0.5;
                    let mz = final_height(mid);
                    let yaw = delta.y.atan2(delta.x) as f32;
                    push_if_in_node(
                        mid,
                        mz + 0.24,
                        Quat::from_rotation_z(yaw),
                        Vec3::new((len * 0.48) as f32, 1.05, 0.28),
                        Shape::Box,
                        Material::PaleLimestone,
                        [0.88, 0.85, 0.78],
                        9,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                }
            }
            prev_reshi = Some(wp);
        }
        emit_seated_dwelling(
            wp,
            scale,
            style,
            site.arch_tint,
            h,
            9,
            node.lod,
            origin,
            max_xy,
            final_height,
            out,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_shepherd_hut<F>(
    site: &SiteInfo,
    style: ArchStyle,
    node: EmitArea,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    if node.lod < 9 {
        return;
    }
    let Some(at) = seat(final_height, site.pos, (5.4, 4.2), 0.0, 0.34) else {
        return;
    };
    let z = at.z;
    emit_foundation(
        site.pos,
        at,
        (4.8, 3.6),
        0.0,
        style,
        9,
        node.lod,
        origin,
        max_xy,
        out,
    );

    // 1. Main Shepherd's Hut (culturally accurate per ArchStyle!).
    let (hut_shape, hut_mat, hut_tint) = match style {
        ArchStyle::Shin => {
            if (site.seed & 1) == 0 {
                (Shape::GableHouse, Material::Timber, [0.84, 0.74, 0.60])
            } else {
                (
                    Shape::GableHouse,
                    Material::OchrePlaster,
                    [0.90, 0.76, 0.56],
                )
            }
        }
        ArchStyle::Reshi => (Shape::GableHouse, Material::Canvas, [0.92, 0.76, 0.44]),
        ArchStyle::Makabak | ArchStyle::Iriali | ArchStyle::Kharbranth => {
            (Shape::Box, Material::OchrePlaster, site.arch_tint)
        }
        ArchStyle::Thaylen => (Shape::GableHouse, Material::Timber, [0.76, 0.68, 0.58]),
        _ => (Shape::StormWedge, Material::FieldStone, site.arch_tint),
    };

    // Reshi coastal shelter stands on a low timber deck.
    if style == ArchStyle::Reshi {
        push_if_in_node(
            site.pos,
            z + 0.35,
            Quat::IDENTITY,
            Vec3::new(5.4, 4.2, 0.55),
            Shape::Box,
            Material::Timber,
            [0.80, 0.72, 0.58],
            9,
            node.lod,
            origin,
            max_xy,
            out,
        );
    }

    push_if_in_node(
        site.pos,
        z + if style == ArchStyle::Reshi { 2.4 } else { 2.0 },
        Quat::IDENTITY,
        Vec3::new(4.8, 3.6, 2.4),
        hut_shape,
        hut_mat,
        hut_tint,
        9,
        node.lod,
        origin,
        max_xy,
        out,
    );

    // Sheltered western (-X) timber doorway / porch overhang.
    if node.lod >= 10 && style != ArchStyle::Reshi {
        push_if_in_node(
            site.pos + DVec2::new(-5.4, 0.0),
            z + 1.35,
            Quat::IDENTITY,
            Vec3::new(1.1, 1.9, 1.55),
            Shape::Box,
            Material::Timber,
            [0.82, 0.74, 0.66],
            10,
            node.lod,
            origin,
            max_xy,
            out,
        );
    }

    // 2. Shinovar Homestead Vernacular (Sacred Stone vs. Soil):
    //    Wooden post-and-rail sheep fence (Material::Timber) + respectful family sacred stone
    //    marker ring on bare ground — NEVER heavy stone chull pens or stone blast walls!
    if style == ArchStyle::Shin {
        if node.lod >= 10 {
            let pen_center = site.pos + DVec2::new(-3.5, -11.5);
            let pen_hx = 7.4f32;
            let pen_hy = 5.6f32;
            let rail_t = 0.14f32;
            let rail_h = 0.16f32;
            let fence_segs = [
                // South rail
                (
                    DVec2::new(0.0, -(pen_hy as f64)),
                    Vec3::new(pen_hx, rail_t, rail_h),
                ),
                // East rail
                (
                    DVec2::new(pen_hx as f64, 0.0),
                    Vec3::new(rail_t, pen_hy, rail_h),
                ),
                // West rail
                (
                    DVec2::new(-(pen_hx as f64), 0.0),
                    Vec3::new(rail_t, pen_hy, rail_h),
                ),
                // North rail left wing (gate gap facing cottage)
                (
                    DVec2::new(-(pen_hx as f64) * 0.54, pen_hy as f64),
                    Vec3::new(pen_hx * 0.46, rail_t, rail_h),
                ),
                // North rail right wing
                (
                    DVec2::new(pen_hx as f64 * 0.66, pen_hy as f64),
                    Vec3::new(pen_hx * 0.34, rail_t, rail_h),
                ),
            ];
            for (off, half) in fence_segs {
                // Rails follow the ground between the posts at their ends.
                let mid = pen_center + off;
                let along_x = half.x > half.y;
                let axis = if along_x { DVec2::X } else { DVec2::Y } * half.x.max(half.y) as f64;
                let (za, zb) = (final_height(mid - axis), final_height(mid + axis));
                let pz = (za + zb) * 0.5;
                let tilt = ((zb - za) * 0.5 / half.x.max(half.y)).atan();
                let rot = if along_x {
                    Quat::from_rotation_y(-tilt)
                } else {
                    Quat::from_rotation_x(tilt)
                };
                for &rail_z in &[0.55f32, 1.15f32] {
                    push_if_in_node(
                        pen_center + off,
                        pz + rail_z,
                        rot,
                        half,
                        Shape::Box,
                        Material::Timber,
                        [0.80, 0.70, 0.54],
                        10,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                }
            }
            // Upright wooden fence corner & gate posts!
            let posts = [
                DVec2::new(-(pen_hx as f64), -(pen_hy as f64)),
                DVec2::new(0.0, -(pen_hy as f64)),
                DVec2::new(pen_hx as f64, -(pen_hy as f64)),
                DVec2::new(-(pen_hx as f64), 0.0),
                DVec2::new(pen_hx as f64, 0.0),
                DVec2::new(-(pen_hx as f64), pen_hy as f64),
                DVec2::new(-(pen_hx as f64) * 0.12, pen_hy as f64),
                DVec2::new(pen_hx as f64 * 0.34, pen_hy as f64),
                DVec2::new(pen_hx as f64, pen_hy as f64),
            ];
            for po in posts {
                let p_xy = pen_center + po;
                let post_z = final_height(p_xy);
                push_if_in_node(
                    p_xy,
                    post_z + 0.65,
                    Quat::IDENTITY,
                    Vec3::new(0.18, 0.16, 0.85),
                    Shape::Cylinder,
                    Material::Timber,
                    [0.72, 0.62, 0.48],
                    10,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }

            // Respectful Family Sacred Stone + low marker stone ring!
            let sacred_pos = site.pos + DVec2::new(-10.5, 8.0);
            let sz = final_height(sacred_pos);
            push_if_in_node(
                sacred_pos,
                sz + 0.55,
                Quat::from_rotation_z(0.65),
                Vec3::new(1.05, 0.88, 0.68),
                Shape::Rock,
                Material::FieldStone,
                [0.78, 0.76, 0.72],
                10,
                node.lod,
                origin,
                max_xy,
                out,
            );
            for k in 0..8usize {
                let ang = k as f64 * (TAU as f64 / 8.0);
                let mp = sacred_pos + DVec2::new(ang.cos() * 3.8, ang.sin() * 3.8);
                let mz = final_height(mp);
                push_if_in_node(
                    mp,
                    mz + 0.16,
                    Quat::from_rotation_z(ang as f32),
                    Vec3::new(0.36, 0.28, 0.20),
                    Shape::Rock,
                    Material::FieldStone,
                    [0.82, 0.80, 0.76],
                    10,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
        return;
    }

    // Reshi coastal huts need no stone blast walls or stone chull pens.
    if style == ArchStyle::Reshi {
        return;
    }

    // 2. Curved / Angled 3-Segment Eastern Storm-Break Chevron Wall (+X side protecting hut, cistern & pen!).
    if !matches!(style, ArchStyle::Iriali | ArchStyle::Kharbranth) {
        let chevron = [
            // Center vertical stone shield due east (+X)
            (DVec2::new(8.6, 0.0), 0.0f32, Vec3::new(0.80, 4.6, 1.70)),
            // Angled NE wing deflecting storms around the storm-capture cistern
            (DVec2::new(7.0, 6.2), 0.42f32, Vec3::new(0.72, 3.4, 1.50)),
            // Angled SE wing protecting the dry-stone chull pen
            (DVec2::new(7.0, -6.2), -0.42f32, Vec3::new(0.72, 3.4, 1.50)),
        ];
        for (off, yaw, half) in chevron {
            let wb_pos = site.pos + off;
            let Some(w) = seat(final_height, wb_pos, (half.x, half.y), yaw, 0.6) else {
                continue;
            };
            let (top, bottom) = (w.z + half.z * 2.0 - 0.3, w.lo - 1.3);
            push_if_in_node(
                wb_pos,
                (top + bottom) * 0.5,
                Quat::from_rotation_z(yaw),
                Vec3::new(half.x, half.y, (top - bottom) * 0.5),
                Shape::Box,
                Material::FieldStone,
                [0.88, 0.85, 0.80],
                10,
                node.lod,
                origin,
                max_xy,
                out,
            );
        }

        // Storm-water cistern in the lee of the NE wing.
        if let Some((cis_pos, cis_r)) = cistern_spec(site) {
            emit_stone_cistern(
                cis_pos,
                cis_r,
                10,
                node.lod,
                origin,
                max_xy,
                final_height,
                out,
            );
        }
    }

    // 3. Dry-Stone Chull Pen (low FieldStone rectangular enclosure immediately south/west of hut!).
    if node.lod >= 10 {
        let pen_center = site.pos + DVec2::new(-3.5, -11.5);
        let pen_hx = 7.2f32;
        let pen_hy = 5.6f32;
        let wall_t = 0.55f32;
        let wall_h = 0.95f32;
        let pen_walls = [
            // South wall (full)
            (
                DVec2::new(0.0, -(pen_hy as f64)),
                Vec3::new(pen_hx, wall_t, wall_h),
            ),
            // East wall (full, highstorm side slightly thicker)
            (
                DVec2::new(pen_hx as f64, 0.0),
                Vec3::new(wall_t * 1.3, pen_hy, wall_h * 1.2),
            ),
            // West wall (full)
            (
                DVec2::new(-(pen_hx as f64), 0.0),
                Vec3::new(wall_t, pen_hy, wall_h),
            ),
            // North wall (left wing, leaving a 3.5 m gate opening facing the hut!)
            (
                DVec2::new(-(pen_hx as f64) * 0.52, pen_hy as f64),
                Vec3::new(pen_hx * 0.48, wall_t, wall_h),
            ),
            // North wall (right wing)
            (
                DVec2::new(pen_hx as f64 * 0.65, pen_hy as f64),
                Vec3::new(pen_hx * 0.35, wall_t, wall_h),
            ),
        ];
        for (off, half) in pen_walls {
            let mid = pen_center + off;
            let axis =
                if half.x > half.y { DVec2::X } else { DVec2::Y } * half.x.max(half.y) as f64;
            let (za, zb) = (final_height(mid - axis), final_height(mid + axis));
            let (top, bottom) = (za.max(zb) + half.z * 2.0 - 0.35, za.min(zb) - 0.5);
            push_if_in_node(
                mid,
                (top + bottom) * 0.5,
                Quat::IDENTITY,
                Vec3::new(half.x, half.y, (top - bottom) * 0.5),
                Shape::Box,
                Material::FieldStone,
                [0.86, 0.84, 0.78],
                10,
                node.lod,
                origin,
                max_xy,
                out,
            );
        }

        // 4. Organic weathered border rocks & scree clusters along the outer yard rim
        //    so the clearing blends naturally into surrounding Roshar bedrock.
        let yard_center = site.pos + DVec2::new(-1.2, -4.5);
        for i in 0..7u64 {
            let h = splitmix64(site.seed as u64 ^ (i + 1).wrapping_mul(0x501D_B04D_1234));
            let h2 = splitmix64(h);
            let h3 = splitmix64(h2);
            let ang = (i as f64 / 7.0) * TAU as f64 + (u64_to_f32(h) as f64 - 0.5) * 0.48;
            // Skip narrow western footpath exit sector so stones don't block the doorway.
            if (ang - PI as f64).abs() < 0.28 {
                continue;
            }
            let dist = 16.5 + 8.5 * u64_to_f32(h2) as f64;
            let rp = yard_center + DVec2::new(ang.cos() * dist * 0.96, ang.sin() * dist * 1.12);
            if rp.x < origin.x - 4.0
                || rp.x > max_xy.x + 4.0
                || rp.y < origin.y - 4.0
                || rp.y > max_xy.y + 4.0
            {
                continue;
            }
            let rz_ground = final_height(rp);
            let rx = 0.85 + 1.35 * u64_to_f32(h3);
            let ry = rx * (0.65 + 0.50 * u64_to_f32(splitmix64(h3)));
            let rz = rx * (0.38 + 0.34 * u64_to_f32(splitmix64(h2 ^ 0x99)));
            let yaw = u64_to_f32(splitmix64(h ^ 0x3333)) * TAU;
            push_if_in_node(
                rp,
                rz_ground + rz * 0.42,
                Quat::from_rotation_z(yaw),
                Vec3::new(rx, ry, rz),
                Shape::Rock,
                Material::FieldStone,
                [0.86, 0.84, 0.79],
                10,
                node.lod,
                origin,
                max_xy,
                out,
            );
        }
    }
}

/// Canonical Purelake village (Fu Abra / Fu Ralis, *TWoK* Interlude I-1):
/// low rockbud-domed stone buildings (`Shape::Dome` in `CremStone`/`FieldStone`) perched on
/// submerged flat stone blocks right at water level, short wading jetties,
/// moored timber sleeping rafts, slender fishing weir poles, and eastern paired stone
/// storm-crevice walls for sheltering rafts during Highstorms.
fn emit_purelake_stilt_village(
    site: &SiteInfo,
    node: EmitArea,
    origin: DVec2,
    max_xy: DVec2,
    out: &mut Vec<Solid>,
) {
    if node.lod < 8 {
        return;
    }

    let mut prev_pos: Option<DVec2> = None;
    for (i, (wp, h, h2)) in stilt_plots(site).enumerate() {
        let h3 = splitmix64(h2);
        // Short, low narrow timber wading jetties (barely above the knee-deep water, NOT elevated highways!).
        if let Some(pp) = prev_pos {
            let mid = (wp + pp) * 0.5;
            let delta = wp - pp;
            let len = delta.length();
            if len > 6.0 && len < 32.0 && (i % 2 == 0) {
                let yaw = delta.y.atan2(delta.x) as f32;
                push_if_in_node(
                    mid,
                    PURELAKE_WATER_Z + 0.32,
                    Quat::from_rotation_z(yaw),
                    Vec3::new((len * 0.44) as f32, 0.92, 0.14),
                    Shape::Box,
                    Material::Timber,
                    [0.80, 0.72, 0.60],
                    9,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
        prev_pos = Some(wp);

        if wp.x < origin.x - 14.0
            || wp.x > max_xy.x + 14.0
            || wp.y < origin.y - 14.0
            || wp.y > max_xy.y + 14.0
        {
            continue;
        }

        let is_inn = i == 0;
        let rx = if is_inn {
            7.4
        } else {
            4.5 + 1.9 * u64_to_f32(h)
        };
        let ry = if is_inn {
            6.8
        } else {
            4.2 + 1.6 * u64_to_f32(h2)
        };
        let dome_h = if is_inn {
            4.4
        } else {
            2.7 + 1.3 * u64_to_f32(h3)
        };
        let yaw = u64_to_f32(h2) * PI;
        let block_top = if is_inn {
            PURELAKE_WATER_Z + 0.58
        } else {
            PURELAKE_WATER_Z + 0.34
        };
        let block_mat = if (h & 1) == 0 {
            Material::CremStone
        } else {
            Material::FieldStone
        };

        // 1. Submerged flat stone foundation block barely emerging from the warm water!
        push_if_in_node(
            wp,
            block_top - 0.55,
            Quat::from_rotation_z(yaw),
            Vec3::new(rx + 0.85, ry + 0.85, 0.55),
            Shape::Box,
            block_mat,
            [0.78, 0.77, 0.73],
            8,
            node.lod,
            origin,
            max_xy,
            out,
        );

        // 2. Low rockbud-domed stone building sitting right at water level!
        let dome_mat = if (h & 2) == 0 {
            Material::CremStone
        } else {
            Material::FieldStone
        };
        let dome_tint = if is_inn {
            [0.88, 0.86, 0.80]
        } else {
            [
                0.82 + 0.06 * u64_to_f32(h3),
                0.80 + 0.05 * u64_to_f32(h),
                0.75,
            ]
        };
        // Seat the bottom of the mesh on the block and retain the low roofline.
        let half_h = dome_h * 0.725;
        push_if_in_node(
            wp,
            block_top + half_h,
            Quat::from_rotation_z(yaw),
            Vec3::new(rx, ry, half_h),
            Shape::Dome,
            dome_mat,
            dome_tint,
            8,
            node.lod,
            origin,
            max_xy,
            out,
        );

        // Warm Nu Ralik lantern finial atop central inn dome.
        if is_inn {
            push_if_in_node(
                wp,
                block_top + dome_h * 1.38,
                Quat::IDENTITY,
                Vec3::new(0.85, 0.80, 0.95),
                Shape::Cylinder,
                Material::StormlightGlass,
                [0.95, 0.88, 0.65],
                8,
                node.lod,
                origin,
                max_xy,
                out,
            );
        }

        // 3. Low timber doorway frame & moored wooden sleeping raft beside the dome!
        if node.lod >= 9 {
            let (sy, cy) = yaw.sin_cos();
            let door_p = wp
                + DVec2::new(
                    -(rx as f64 + 0.35) * cy as f64,
                    -(rx as f64 + 0.35) * sy as f64,
                );
            push_if_in_node(
                door_p,
                block_top + 0.95,
                Quat::from_rotation_z(yaw),
                Vec3::new(0.55, 1.35, 1.05),
                Shape::Box,
                Material::Timber,
                [0.74, 0.64, 0.52],
                9,
                node.lod,
                origin,
                max_xy,
                out,
            );

            // Moored wooden sleeping raft floating right on the turquoise surface!
            if (i % 2 == 1) || is_inn {
                let raft_ang = yaw + 1.15;
                let raft_p = wp
                    + DVec2::new(
                        raft_ang.cos() as f64 * (rx as f64 + 4.4),
                        raft_ang.sin() as f64 * (ry as f64 + 4.4),
                    );
                push_if_in_node(
                    raft_p,
                    PURELAKE_WATER_Z + 0.10,
                    Quat::from_rotation_z(raft_ang + 0.3),
                    Vec3::new(2.25, 1.15, 0.14),
                    Shape::Box,
                    Material::Timber,
                    [0.78, 0.68, 0.54],
                    9,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                // Slender mooring pole beside the raft.
                push_if_in_node(
                    raft_p + DVec2::new(2.5, 0.4),
                    PURELAKE_WATER_Z + 0.95,
                    Quat::IDENTITY,
                    Vec3::new(0.14, 0.11, 1.45),
                    Shape::Cylinder,
                    Material::Timber,
                    [0.68, 0.58, 0.46],
                    9,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
    }

    // 4. Slender wooden fishing / weir poles arcing through the surrounding shallows!
    if node.lod >= 9 {
        let weir_poles = if site.is_canonical { 14 } else { 10 };
        let weir_r = site.radius_m as f64 * 0.46;
        for k in 0..weir_poles {
            let hp = splitmix64(site.seed as u64 ^ (k as u64).wrapping_mul(0xF154_901E));
            // Two graceful fishing-weir arcs on the NW and SW flanks of the village.
            let arc_base = if k < weir_poles / 2 { 2.35 } else { -2.45 };
            let local_i = (k % (weir_poles / 2)) as f64;
            let ang = arc_base + local_i * 0.14;
            let dist = weir_r + (local_i * 4.5) + (u64_to_f32(hp) as f64 - 0.5) * 3.0;
            let pole_p = site.pos + DVec2::new(ang.cos() * dist, ang.sin() * dist);
            let pole_h = 1.9 + 0.9 * u64_to_f32(splitmix64(hp));
            push_if_in_node(
                pole_p,
                PURELAKE_WATER_Z + pole_h * 0.72,
                Quat::IDENTITY,
                Vec3::new(0.15, 0.11, pole_h),
                Shape::Cylinder,
                Material::Timber,
                [0.70, 0.62, 0.50],
                9,
                node.lod,
                origin,
                max_xy,
                out,
            );
        }
    }

    // 5. Eastern paired stone storm-crevice walls (+X windward edge, 5.5 m sheltered crevice
    //    between twin N-S stone ridges where Purelake fishermen shove rafts during Highstorms!).
    let crevice_center = site.pos + DVec2::new(site.radius_m as f64 * 0.58, 0.0);
    if crevice_center.x + 28.0 >= origin.x
        && crevice_center.x - 28.0 <= max_xy.x
        && crevice_center.y + 32.0 >= origin.y
        && crevice_center.y - 32.0 <= max_xy.y
    {
        for &dx_wall in &[-3.6_f64, 3.6_f64] {
            for &dy_seg in &[-9.0_f64, 0.0_f64, 9.0_f64] {
                let rp = crevice_center + DVec2::new(dx_wall, dy_seg);
                push_if_in_node(
                    rp,
                    PURELAKE_WATER_Z + 1.55,
                    Quat::IDENTITY,
                    Vec3::new(1.85, 5.2, 2.25),
                    Shape::Rock,
                    Material::FieldStone,
                    [0.72, 0.73, 0.70],
                    8,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_monastery<F>(
    site: &SiteInfo,
    style: ArchStyle,
    node: EmitArea,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    if node.lod < 7 {
        return;
    }
    let Some(at) = seat(final_height, site.pos, (34.0, 26.0), 0.0, 0.3) else {
        return;
    };
    let z = at.z;
    emit_foundation(
        site.pos,
        at,
        (34.0, 26.0),
        0.0,
        ArchStyle::Iriali,
        7,
        node.lod,
        origin,
        max_xy,
        out,
    );
    // Raised bare stone terrace plinth.
    push_if_in_node(
        site.pos,
        z + 1.8,
        Quat::IDENTITY,
        Vec3::new(34.0, 26.0, 2.2),
        Shape::Box,
        Material::PaleLimestone,
        [0.95, 0.94, 0.90],
        7,
        node.lod,
        origin,
        max_xy,
        out,
    );
    if style == ArchStyle::Shin {
        // Canonical Shinovar soldier/shaman monastery: stark towering stone-block keep
        // on bare rock with narrow slit windows, flanked by wooden soldier barracks!
        push_if_in_node(
            site.pos,
            z + 13.5,
            Quat::IDENTITY,
            Vec3::new(16.0, 14.0, 12.0),
            Shape::Box,
            Material::DarkAshlar,
            [0.78, 0.78, 0.80],
            7,
            node.lod,
            origin,
            max_xy,
            out,
        );
        push_if_in_node(
            site.pos,
            z + 27.0,
            Quat::IDENTITY,
            Vec3::new(17.0, 15.0, 2.2),
            Shape::SteppedTier,
            Material::PaleLimestone,
            [0.86, 0.85, 0.82],
            7,
            node.lod,
            origin,
            max_xy,
            out,
        );
    } else {
        // Non-Shin monastery sanctuary hall.
        push_if_in_node(
            site.pos,
            z + 10.0,
            Quat::IDENTITY,
            Vec3::new(22.0, 14.0, 7.2),
            Shape::StormWedge,
            Material::PaleLimestone,
            site.arch_tint,
            7,
            node.lod,
            origin,
            max_xy,
            out,
        );
    }
    // Outer wooden soldier barracks / cloister wings.
    if node.lod >= 9 {
        for side in [-1.0, 1.0] {
            let wp = site.pos + DVec2::new(0.0, side * 36.0);
            let Some(at) = seat(final_height, wp, (26.0, 6.5), 0.0, 0.3) else {
                continue;
            };
            let wz = at.z;
            emit_foundation(
                wp,
                at,
                (26.0, 6.5),
                0.0,
                ArchStyle::Vorin,
                9,
                node.lod,
                origin,
                max_xy,
                out,
            );
            push_if_in_node(
                wp,
                wz + 4.2,
                Quat::IDENTITY,
                Vec3::new(26.0, 6.5, 4.6),
                Shape::GableHouse,
                Material::Timber,
                [0.84, 0.76, 0.64],
                9,
                node.lod,
                origin,
                max_xy,
                out,
            );
        }
    }
}

/// Emit a stone/timber arched bridge spanning cleanly from bank `p_a` (`z_a`) to `p_b` (`z_b`)
/// across a river or creek, with stone abutments, intermediate piers on wide spans, and parapets.
#[allow(clippy::too_many_arguments)]
fn emit_arched_bridge(
    p_a: DVec2,
    p_b: DVec2,
    z_a: f32,
    z_b: f32,
    water_z: f32,
    half_width: f32,
    paved: bool,
    min_lod: u8,
    node_lod: u8,
    origin: DVec2,
    max_xy: DVec2,
    out: &mut Vec<Solid>,
) {
    let delta = p_b - p_a;
    let span = delta.length();
    if !(8.0..=420.0).contains(&span) {
        return;
    }
    // Both abutments sit on dry banks, and the deck stays walkable.
    if (z_a - z_b).abs() > (span as f32 * 0.14).max(4.0)
        || z_a.min(z_b) < water_z - 0.8
        || z_a.max(z_b) > water_z + 45.0
    {
        return;
    }
    let dir = delta / span;
    let yaw = delta.y.atan2(delta.x) as f32;
    let perp = DVec2::new(-dir.y, dir.x);
    let arch_crown = ((span as f32) * 0.042).clamp(1.3, 4.8);
    let base_clear_z = z_a.max(z_b).max(water_z + 1.4);
    let n_segs = ((span / 12.0).ceil() as usize).clamp(3, 36);
    let deck_mat = if paved {
        Material::CremStone
    } else {
        Material::Timber
    };
    let deck_tint = if paved {
        [0.88, 0.86, 0.82]
    } else {
        [0.80, 0.72, 0.60]
    };

    let height_at = |u: f32| -> f32 {
        let lin = z_a + (z_b - z_a) * u;
        let arch = 4.0 * u * (1.0 - u) * arch_crown;
        (lin + arch).max(water_z + 1.15 + arch * 0.6)
    };

    for i in 0..n_segs {
        let u0 = i as f32 / n_segs as f32;
        let u1 = (i + 1) as f32 / n_segs as f32;
        let um = 0.5 * (u0 + u1);
        let z0 = height_at(u0);
        let z1 = height_at(u1);
        let zm = 0.5 * (z0 + z1);
        let seg_len = (span / n_segs as f64) as f32;
        let pitch_y = -((z1 - z0) / seg_len.max(0.5)).atan();
        let rot = Quat::from_rotation_z(yaw) * Quat::from_rotation_y(pitch_y);
        let seg_xy = p_a + delta * (um as f64);

        // Arched deck segment.
        push_if_in_node(
            seg_xy,
            zm + 0.35,
            rot,
            Vec3::new(seg_len * 0.54, half_width, 0.45),
            Shape::Box,
            deck_mat,
            deck_tint,
            min_lod,
            node_lod,
            origin,
            max_xy,
            out,
        );

        // Low stone/timber parapet curbs flanking the roadway.
        if node_lod > min_lod {
            for side in [-1.0f64, 1.0f64] {
                let curb_xy = seg_xy + perp * (side * (half_width as f64 - 0.32));
                push_if_in_node(
                    curb_xy,
                    zm + 1.05,
                    rot,
                    Vec3::new(seg_len * 0.52, 0.32, 0.52),
                    Shape::Box,
                    Material::DarkAshlar,
                    [0.84, 0.84, 0.82],
                    min_lod + 1,
                    node_lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
    }

    // Anchored stone bank abutments at both ends.
    let abut_rot = Quat::from_rotation_z(yaw);
    for (ep, ez) in [(p_a, z_a), (p_b, z_b)] {
        push_if_in_node(
            ep,
            ez - 2.6,
            abut_rot,
            Vec3::new(2.2, half_width + 0.55, 3.4),
            Shape::Box,
            Material::DarkAshlar,
            [0.82, 0.82, 0.80],
            min_lod,
            node_lod,
            origin,
            max_xy,
            out,
        );
    }

    // Intermediate stone river piers on wider spans (> 28 m).
    if span > 28.0 {
        let piers = ((span / 26.0).floor() as usize).clamp(1, 16);
        for k in 1..=piers {
            let u = k as f32 / (piers + 1) as f32;
            let pp = p_a + delta * (u as f64);
            let deck_top = height_at(u).max(base_clear_z);
            let pier_h = ((deck_top - (water_z - 2.5)) * 0.5).clamp(2.0, 28.0);
            push_if_in_node(
                pp,
                deck_top - pier_h,
                abut_rot,
                Vec3::new(1.5, half_width + 0.65, pier_h),
                Shape::Box,
                Material::DarkAshlar,
                [0.78, 0.78, 0.76],
                min_lod,
                node_lod,
                origin,
                max_xy,
                out,
            );
        }
    }
}

/// Emit stone/timber arched bridges where trade roads cross rivers/creeks, and space sturdy
/// east-sloped stone storm-shelter waystations (with glowing `StormlightGlass` lantern slits!)
/// along major highways between cities.
#[allow(clippy::too_many_arguments)]
fn emit_road_bridges_and_shelters<F>(
    world: &WorldPack,
    node: EmitArea,
    ctx: &ZoneHabContext<'_>,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    // Wider than the longest bridge (420 m) plus its bank samples, so that every area touched by a
    // crossing sees both of its banks.
    let pad = 520.0;
    let bmin = origin - DVec2::splat(pad);
    let bmax = max_xy + DVec2::splat(pad);

    for rd in &ctx.roads {
        let waystation_spacing = 1_500.0f64;

        for (s_idx, seg) in rd.points.windows(2).enumerate() {
            let cum_dist = rd.along_m[s_idx];
            let a = seg[0];
            let b = seg[1];
            let seg_vec = b - a;
            let seg_len = seg_vec.length();
            if seg_len < 1.0 {
                continue;
            }
            let dir = seg_vec / seg_len;
            let perp = DVec2::new(-dir.y, dir.x);

            // Quick segment AABB reject against padded tile bounds.
            let smin = a.min(b);
            let smax = a.max(b);
            if smax.x < bmin.x || smin.x > bmax.x || smax.y < bmin.y || smin.y > bmax.y {
                continue;
            }

            // Compute parametric overlap [t0, t1] with padded tile bounds (exact slab clip).
            let mut t0 = 0.0f64;
            let mut t1 = 1.0f64;
            for axis in 0..2 {
                let (o, d, lo, hi) = if axis == 0 {
                    (a.x, seg_vec.x, bmin.x, bmax.x)
                } else {
                    (a.y, seg_vec.y, bmin.y, bmax.y)
                };
                if d.abs() < 1e-6 {
                    if o < lo || o > hi {
                        t0 = 2.0;
                        break;
                    }
                } else {
                    let inv = 1.0 / d;
                    let mut ta = (lo - o) * inv;
                    let mut tb = (hi - o) * inv;
                    if ta > tb {
                        std::mem::swap(&mut ta, &mut tb);
                    }
                    t0 = t0.max(ta);
                    t1 = t1.min(tb);
                }
            }
            if t0 > t1 {
                continue;
            }

            // 1. Roadside Storm-Shelter Waystations every ~1,500 m along major trade roads!
            let s_start = cum_dist + t0 * seg_len;
            let s_end = cum_dist + t1 * seg_len;
            let first_k = (s_start / waystation_spacing).ceil().max(1.0) as i64;
            let last_k = (s_end / waystation_spacing).floor() as i64;
            for k in first_k..=last_k {
                let dist_along = k as f64 * waystation_spacing - cum_dist;
                if dist_along < 0.0 || dist_along >= seg_len {
                    continue;
                }
                let road_p = a + dir * dist_along;
                // Prefer placing shelter on the western (-X) lee side of the road when N-S.
                let side = if perp.x < 0.0 { 1.0 } else { -1.0 };
                let wp = road_p + perp * (side * (rd.width_m as f64 * 0.5 + 14.5));
                if wp.x < origin.x - 24.0
                    || wp.x > max_xy.x + 24.0
                    || wp.y < origin.y - 24.0
                    || wp.y > max_xy.y + 24.0
                {
                    continue;
                }
                // Skip inside existing settlements/spots.
                let near_site = ctx
                    .sites
                    .iter()
                    .any(|s| wp.distance(s.pos) < s.radius_m as f64 * 1.18 + 40.0)
                    || ctx
                        .spots
                        .iter()
                        .any(|sp| wp.distance(sp.center) < sp.radius_m as f64 + 35.0);
                if near_site {
                    continue;
                }
                let g = geo_sample(world, wp);
                if g.is_water
                    || g.chasm > 0.14
                    || g.height < 4.0
                    || matches!(
                        g.biome,
                        Biome::Shinovar | Biome::AimianRuins | Biome::NightwatcherValley
                    )
                {
                    continue;
                }
                let Some(at) = seat(final_height, wp, (8.0, 5.6), 0.0, 0.22) else {
                    continue;
                };
                let wz = at.z;
                emit_foundation(
                    wp,
                    at,
                    (7.4, 5.0),
                    0.0,
                    ArchStyle::Vorin,
                    8,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                let h_ws = hash2(world.seed ^ 0x5704_9001, rd.road as i64, k);
                let mat = if (h_ws & 1) == 0 {
                    Material::DarkAshlar
                } else {
                    Material::CremStone
                };
                // Sturdy east-sloped StormWedge shelter bunker!
                push_if_in_node(
                    wp,
                    wz + 2.9,
                    Quat::IDENTITY,
                    Vec3::new(7.4, 5.0, 3.3),
                    Shape::StormWedge,
                    mat,
                    [0.86, 0.85, 0.82],
                    8,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                // Eastern angled stone windbreak wing (+X side).
                push_if_in_node(
                    wp + DVec2::new(10.2, 0.0),
                    wz + 0.8,
                    Quat::IDENTITY,
                    Vec3::new(0.85, 6.2, 3.2),
                    Shape::Box,
                    Material::FieldStone,
                    [0.84, 0.82, 0.78],
                    9,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
                // Recessed western (-X) timber storm-door porch & glowing StormlightGlass lantern slits!
                if node.lod >= 9 {
                    push_if_in_node(
                        wp + DVec2::new(-8.1, 0.0),
                        wz + 1.6,
                        Quat::IDENTITY,
                        Vec3::new(1.1, 2.2, 1.8),
                        Shape::Box,
                        Material::Timber,
                        [0.78, 0.70, 0.62],
                        9,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                    // Glowing sapphire StormlightGlass lantern slits flanking the sheltered western doorway!
                    for dy_s in [-2.6f64, 2.6f64] {
                        push_if_in_node(
                            wp + DVec2::new(-7.45, dy_s),
                            wz + 3.2,
                            Quat::IDENTITY,
                            Vec3::new(0.28, 0.75, 0.42),
                            Shape::Box,
                            Material::StormlightGlass,
                            [0.76, 0.96, 1.38],
                            9,
                            node.lod,
                            origin,
                            max_xy,
                            out,
                        );
                    }
                    // Infused Stormlight wayfinder beacon atop the western roof ridge!
                    push_if_in_node(
                        wp + DVec2::new(-5.8, 0.0),
                        wz + 6.4,
                        Quat::IDENTITY,
                        Vec3::new(0.45, 0.45, 0.72),
                        Shape::Cylinder,
                        Material::StormlightGlass,
                        [0.78, 0.98, 1.42],
                        9,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                }
            }
        }

        emit_road_crossings(
            world,
            rd,
            bmin,
            bmax,
            node,
            origin,
            max_xy,
            final_height,
            out,
        );
    }
}

/// Bridges where a road crosses rivers and chasms. Banks are found by walking the road on a grid
/// of distances that does not depend on the area, so neighbouring areas agree on every bridge.
#[allow(clippy::too_many_arguments)]
fn emit_road_crossings<F: FnMut(DVec2) -> f32>(
    world: &WorldPack,
    rd: &RoadPart,
    bmin: DVec2,
    bmax: DVec2,
    node: EmitArea,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) {
    const STEP: f64 = 12.0;
    /// Rivers are known from more than this many steps away.
    const SKIP: i64 = 20;
    #[derive(Clone, Copy, PartialEq)]
    enum Gap {
        River(f32),
        Chasm,
    }
    let Some(base) = land(world).base() else {
        return;
    };
    let (first, last) = (rd.along_m[0], *rd.along_m.last().unwrap());
    let at = |d: f64| {
        let k = rd
            .along_m
            .partition_point(|a| *a <= d)
            .clamp(1, rd.points.len() - 1);
        let (a, b) = (rd.along_m[k - 1], rd.along_m[k]);
        rd.points[k - 1].lerp(rd.points[k], ((d - a) / (b - a).max(1e-6)).clamp(0.0, 1.0))
    };
    // The last dry point, and the gap being crossed since.
    let mut dry: Option<f64> = None;
    let mut gap: Option<Gap> = None;
    let mut i = ((first / STEP) as i64).div_euclid(SKIP) * SKIP;
    while i as f64 * STEP <= last {
        let (k, d) = (i, i as f64 * STEP);
        i += 1;
        let p = at(d);
        let coarse = k % SKIP == 0;
        if d < first || p.x < bmin.x || p.x > bmax.x || p.y < bmin.y || p.y > bmax.y {
            (dry, gap) = (None, None);
            continue;
        }
        let t = base.sample(p, crate::geology::GROUND_TRUTH_CELL_M);
        if coarse && t.river_m == f32::INFINITY && t.chasm <= 0.0 && base.chasms.inside(p) <= 0.0 {
            (dry, gap) = (None, None);
            i = k + SKIP;
            continue;
        }
        let here = if t.river_m < t.river_width * 0.5 + 1.0 {
            Some(Gap::River(t.river_level))
        } else if t.chasm > 0.22 {
            Some(Gap::Chasm)
        } else {
            None
        };
        if here.is_some() {
            gap = gap.or(here);
            continue;
        }
        if let (Some(from), Some(gap)) = (dry, gap) {
            let solid = |d: f64, h: &mut F| {
                let p = at(d.clamp(first, last));
                match gap {
                    Gap::River(water) => h(p) > water + 1.2,
                    Gap::Chasm => base.sample(p, 0.5).chasm < 0.04,
                }
            };
            let (mut a, mut b) = (from, d);
            for _ in 0..8 {
                a -= if solid(a, final_height) {
                    0.0
                } else {
                    STEP * 0.5
                };
                b += if solid(b, final_height) {
                    0.0
                } else {
                    STEP * 0.5
                };
            }
            let (pa, pb) = (at(a.max(first)), at(b.min(last)));
            let (za, zb) = (final_height(pa), final_height(pb));
            let half_width = (rd.width_m * 0.44).clamp(3.2, 8.5);
            match gap {
                Gap::River(water) => {
                    let shin = sample_macro_smooth(world, pa).biome == Biome::Shinovar;
                    emit_arched_bridge(
                        pa,
                        pb,
                        za,
                        zb,
                        water,
                        half_width,
                        rd.paved && !shin,
                        8,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                }
                Gap::Chasm => {
                    let span = pa.distance(pb) as f32;
                    if (6.0..110.0).contains(&span) && (za - zb).abs() < span * 0.22 {
                        let c = Crossing {
                            a: pa,
                            b: pb,
                            za,
                            zb,
                        };
                        emit_chasm_bridge(&c, half_width.min(4.5), node.lod, origin, max_xy, out);
                    }
                }
            }
        }
        (dry, gap) = (Some(d), None);
    }
}

/// Timber footbridges where village lanes cross rivers.
#[allow(clippy::too_many_arguments)]
fn emit_lane_bridges<F>(
    world: &WorldPack,
    node: EmitArea,
    ctx: &ZoneHabContext<'_>,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    for site in &ctx.sites {
        // 1. Arched creek footbridges along village/hamlet approach lanes.
        for lane in site.lanes.iter().flatten() {
            let delta = lane.b - lane.a;
            let len = delta.length();
            if len < 10.0 {
                continue;
            }
            let lmin = lane.a.min(lane.b);
            let lmax = lane.a.max(lane.b);
            if lmax.x < origin.x - 32.0
                || lmin.x > max_xy.x + 32.0
                || lmax.y < origin.y - 32.0
                || lmin.y > max_xy.y + 32.0
            {
                continue;
            }
            let dir = delta / len;
            let steps = ((len / 10.0).ceil() as usize).clamp(4, 36);
            let mut in_w = false;
            let mut enter_d = 0.0f64;
            let mut wz = 0.0f32;
            for i in 0..=steps {
                let d_cur = (i as f64 / steps as f64) * len;
                let p = lane.a + dir * d_cur;
                let g = geo_sample(world, p);
                let is_fresh = g.ground == Ground::PurelakeWater;
                if is_fresh && !in_w {
                    in_w = true;
                    enter_d = (d_cur - 8.0).max(0.0);
                    wz = g.height;
                } else if !is_fresh && in_w {
                    in_w = false;
                    let p_a = lane.a + dir * enter_d;
                    let p_b = lane.a + dir * d_cur;
                    let za = final_height(p_a);
                    let zb = final_height(p_b);
                    emit_arched_bridge(
                        p_a,
                        p_b,
                        za,
                        zb,
                        wz,
                        (lane.half_width * 0.85).clamp(1.6, 3.0),
                        false,
                        10,
                        node.lod,
                        origin,
                        max_xy,
                        out,
                    );
                }
            }
        }
    }
}

/// Sparse weathered roofless/broken ancient cyclopean stone ruins (`FieldStone` / `DarkAshlar`)
/// across Aimia (`Biome::AimianRuins`) — replacing all living wilderness villages & shepherd huts!
#[allow(clippy::too_many_arguments)]
fn emit_aimian_ruins<F>(
    world: &WorldPack,
    node: EmitArea,
    ctx: &ZoneHabContext<'_>,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    const RUIN_CELL_M: f64 = 900.0;
    let pad = 42.0;
    let ix0 = ((origin.x - pad) / RUIN_CELL_M).floor() as i64;
    let iy0 = ((origin.y - pad) / RUIN_CELL_M).floor() as i64;
    let ix1 = ((max_xy.x + pad) / RUIN_CELL_M).floor() as i64;
    let iy1 = ((max_xy.y + pad) / RUIN_CELL_M).floor() as i64;

    for iy in iy0..=iy1 {
        for ix in ix0..=ix1 {
            let h = hash2(world.seed ^ 0xA141_A001, ix, iy);
            if u64_to_f32(h) > 0.28 {
                continue;
            }
            let h2 = splitmix64(h);
            let h3 = splitmix64(h2);
            let wp = DVec2::new(
                (ix as f64 + 0.20 + 0.60 * u64_to_f32(h2) as f64) * RUIN_CELL_M,
                (iy as f64 + 0.20 + 0.60 * u64_to_f32(h3) as f64) * RUIN_CELL_M,
            );
            if wp.x < origin.x - pad
                || wp.x > max_xy.x + pad
                || wp.y < origin.y - pad
                || wp.y > max_xy.y + pad
            {
                continue;
            }
            if ctx
                .spots
                .iter()
                .any(|sp| wp.distance(sp.center) < sp.radius_m as f64 + 80.0)
            {
                continue;
            }
            let g = geo_sample(world, wp);
            if g.is_water || g.height < 2.5 || g.slope > 0.3 || g.biome != Biome::AimianRuins {
                continue;
            }
            let base_yaw = u64_to_f32(splitmix64(h3)) * TAU;
            let (sy, cy) = base_yaw.sin_cos();

            // 1. Roofless broken cyclopean wall remnants (dark smoke-stained ashlar & crem-melted stone).
            let wall_offsets = [
                (0.0f64, 9.0f64, 9.5f32, 1.35f32, 3.8f32, 0.0f32),
                (-9.0, 0.0, 1.35, 8.2, 3.1, 0.08),
                (9.2, -3.0, 1.35, 6.0, 2.4, -0.09),
            ];
            for (k, &(lx, ly, hx, hy, hz, tilt)) in wall_offsets.iter().enumerate() {
                let rx = lx * cy as f64 - ly * sy as f64;
                let ry = lx * sy as f64 + ly * cy as f64;
                let p = wp + DVec2::new(rx, ry);
                let pz = final_height(p);
                let mat = if (k & 1) == 0 {
                    Material::DarkAshlar
                } else {
                    Material::FieldStone
                };
                let rot = Quat::from_rotation_z(base_yaw) * Quat::from_rotation_x(tilt);
                push_if_in_node(
                    p,
                    pz + hz * 0.72 - 1.2,
                    rot,
                    Vec3::new(hx, hy, hz + 0.8),
                    Shape::Box,
                    mat,
                    [0.52, 0.54, 0.52],
                    8,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }

            // 2. Shattered cyclopean colonnade pillar stubs of uneven height!
            for k in 0..3usize {
                let hk = splitmix64(h3 ^ (k as u64 + 1).wrapping_mul(0xC010_44AD));
                let ang = base_yaw as f64 + k as f64 * 2.1 + 0.4;
                let dist = 12.0 + 7.5 * u64_to_f32(hk) as f64;
                let p = wp + DVec2::new(ang.cos() * dist, ang.sin() * dist);
                let pz = final_height(p);
                let col_h = 2.4 + 3.6 * u64_to_f32(splitmix64(hk));
                push_if_in_node(
                    p,
                    pz + col_h * 0.75 - 0.8,
                    Quat::from_rotation_y((u64_to_f32(hk) - 0.5) * 0.12),
                    Vec3::new(1.45, 1.30, col_h),
                    Shape::Cylinder,
                    Material::DarkAshlar,
                    [0.48, 0.50, 0.49],
                    8,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }

            // 3. Crem-melted stone rubble heap inside the roofless ruin.
            if node.lod >= 9 {
                let rz = final_height(wp);
                push_if_in_node(
                    wp + DVec2::new(2.2, -1.8),
                    rz + 0.9,
                    Quat::from_rotation_z(base_yaw + 0.5),
                    Vec3::new(3.8, 2.9, 1.4),
                    Shape::Rock,
                    Material::FieldStone,
                    [0.56, 0.58, 0.55],
                    9,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
    }
}

/// Sparse weathered ancient Natan granite ruins (`DarkAshlar` / `FieldStone` broken columns,
/// half-buried walls, and crem-encrusted foundations) across the Unclaimed Hills (`Biome::StormBarrens`).
#[allow(clippy::too_many_arguments)]
fn emit_natan_ruins<F>(
    world: &WorldPack,
    node: EmitArea,
    ctx: &ZoneHabContext<'_>,
    origin: DVec2,
    max_xy: DVec2,
    final_height: &mut F,
    out: &mut Vec<Solid>,
) where
    F: FnMut(DVec2) -> f32,
{
    const NATAN_CELL_M: f64 = 1_800.0;
    let pad = 48.0;
    let ix0 = ((origin.x - pad) / NATAN_CELL_M).floor() as i64;
    let iy0 = ((origin.y - pad) / NATAN_CELL_M).floor() as i64;
    let ix1 = ((max_xy.x + pad) / NATAN_CELL_M).floor() as i64;
    let iy1 = ((max_xy.y + pad) / NATAN_CELL_M).floor() as i64;

    for iy in iy0..=iy1 {
        for ix in ix0..=ix1 {
            let h = hash2(world.seed ^ 0x4A7A_4001, ix, iy);
            if u64_to_f32(h) > 0.22 {
                continue;
            }
            let h2 = splitmix64(h);
            let h3 = splitmix64(h2);
            let wp = DVec2::new(
                (ix as f64 + 0.20 + 0.60 * u64_to_f32(h2) as f64) * NATAN_CELL_M,
                (iy as f64 + 0.20 + 0.60 * u64_to_f32(h3) as f64) * NATAN_CELL_M,
            );
            if wp.x < origin.x - pad
                || wp.x > max_xy.x + pad
                || wp.y < origin.y - pad
                || wp.y > max_xy.y + pad
            {
                continue;
            }
            let near_existing = ctx
                .sites
                .iter()
                .any(|s| wp.distance(s.pos) < s.radius_m as f64 + 90.0)
                || ctx
                    .spots
                    .iter()
                    .any(|sp| wp.distance(sp.center) < sp.radius_m as f64 + 90.0);
            if near_existing {
                continue;
            }
            let g = geo_sample(world, wp);
            if g.is_water || g.height < 4.0 || g.slope > 0.14 || g.biome != Biome::StormBarrens {
                continue;
            }

            let base_yaw = u64_to_f32(splitmix64(h3)) * TAU;
            let z0 = final_height(wp);
            // 1. Crem-encrusted ancient granite stepped foundation plinth.
            push_if_in_node(
                wp,
                z0 + 0.6,
                Quat::from_rotation_z(base_yaw),
                Vec3::new(11.5, 8.5, 1.8),
                Shape::SteppedTier,
                Material::FieldStone,
                [0.64, 0.64, 0.62],
                8,
                node.lod,
                origin,
                max_xy,
                out,
            );

            // 2. Half-buried broken Natan granite wall segments (slightly tilted by centuries of highstorms).
            for (k, &(dx_l, dy_l, tilt)) in [(-7.5_f64, 4.5_f64, 0.07_f32), (8.0, -5.0, -0.06)]
                .iter()
                .enumerate()
            {
                let p = wp + DVec2::new(dx_l, dy_l);
                let pz = final_height(p);
                push_if_in_node(
                    p,
                    pz + 2.2 - 1.1,
                    Quat::from_rotation_z(base_yaw + k as f32 * FRAC_PI_2)
                        * Quat::from_rotation_x(tilt),
                    Vec3::new(6.8, 1.15, 2.9),
                    Shape::Box,
                    Material::DarkAshlar,
                    [0.60, 0.63, 0.67],
                    8,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }

            // 3. Weathered Natanatan granite watch-monoliths & broken columns!
            for k in 0..3usize {
                let hk = splitmix64(h2 ^ (k as u64 + 1).wrapping_mul(0x4A7A_C011));
                let ang = base_yaw as f64 + k as f64 * 1.9;
                let dist = 9.5 + 6.5 * u64_to_f32(hk) as f64;
                let p = wp + DVec2::new(ang.cos() * dist, ang.sin() * dist);
                let pz = final_height(p);
                let col_h = 3.2 + 4.0 * u64_to_f32(splitmix64(hk));
                push_if_in_node(
                    p,
                    pz + col_h * 0.72 - 0.9,
                    Quat::from_rotation_y(-0.06), // leaned slightly west by millennia of highstorms!
                    Vec3::new(1.25, 1.05, col_h),
                    Shape::Cylinder,
                    Material::DarkAshlar,
                    [0.58, 0.62, 0.68],
                    8,
                    node.lod,
                    origin,
                    max_xy,
                    out,
                );
            }
        }
    }
}

/// Find a scenic Alethi verified river-valley / amphitheater lait vista with a smooth calm
/// verified river (`Ground::PurelakeWater`, zero cliff-creek intersections!), a steep protective
/// eastern shelter cliff (`>= 20 m`), and a dry sheltered village/hamlet with storm-capture
/// cistern, curved eastern windbreak wall, and terraced lavis farmland!
///
/// Returns `(world_xy, ground_z)`.
pub fn find_river_lait_vista(world: &WorldPack) -> (DVec2, f32) {
    let aleth_center = world
        .nations
        .iter()
        .find(|n| n.primary_biome == Biome::AlethiHeartland)
        .map(|n| n.center)
        .unwrap_or_else(|| DVec2::new(4_108_288.0, 1_550_000.0));

    let search_min = aleth_center - DVec2::new(560_000.0, 420_000.0);
    let search_max = aleth_center + DVec2::new(420_000.0, 420_000.0);
    let rivers = crate::geology::filter_rivers(world, search_min, search_max, 2_400.0);

    // Pre-collect confluence points inside search box for scenic confluence bonus!
    let conf_pts: Vec<DVec2> = world
        .rivers
        .iter()
        .filter(|r| matches!(r.mouth, roshar_pack::RiverMouth::Confluence(_)))
        .filter_map(|r| r.points.last().copied())
        .filter(|p| {
            p.x >= search_min.x && p.x <= search_max.x && p.y >= search_min.y && p.y <= search_max.y
        })
        .collect();

    // Collect candidate `VILLAGE_CELL_M` cells along verified rivers first (blazingly fast & focused),
    // plus fallback cells around `aleth_center`.
    let mut candidate_cells: std::collections::BTreeSet<(i64, i64)> =
        std::collections::BTreeSet::new();
    for riv in &rivers {
        for seg in riv.points.windows(2) {
            let len = seg[0].distance(seg[1]);
            let steps = ((len / 2_000.0).ceil() as usize).max(1);
            for s in 0..=steps {
                let p = seg[0].lerp(seg[1], s as f64 / steps as f64);
                if p.x < search_min.x
                    || p.x > search_max.x
                    || p.y < search_min.y
                    || p.y > search_max.y
                {
                    continue;
                }
                let cx = (p.x / VILLAGE_CELL_M).floor() as i64;
                let cy = (p.y / VILLAGE_CELL_M).floor() as i64;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        candidate_cells.insert((cx + dx, cy + dy));
                    }
                }
            }
        }
    }
    if candidate_cells.is_empty() {
        let bx = (aleth_center.x / VILLAGE_CELL_M).floor() as i64;
        let by = (aleth_center.y / VILLAGE_CELL_M).floor() as i64;
        for dy in -20..=20 {
            for dx in -20..=20 {
                candidate_cells.insert((bx + dx, by + dy));
            }
        }
    }

    let mut best_score = f32::NEG_INFINITY;
    let mut best_xy = aleth_center;

    for (cx, cy) in candidate_cells {
        let Some(site) = eval_proc_village(world, cx, cy, &world.settlements) else {
            continue;
        };
        if site.biome != Biome::AlethiHeartland {
            continue;
        }
        // A village centre can be just behind the bluff. Also try facing the
        // river from the edges of the settlement, without moving any houses.
        if let Some(base) = land(world).base() {
            let at = base.sample(site.pos, 8.0);
            if at.river_m > at.river_width * 0.5 + 380.0 {
                continue;
            }
        }
        let edge = (site.radius_m as f64).min(100.0);
        for offset in [DVec2::ZERO, DVec2::X, DVec2::NEG_X, DVec2::Y, DVec2::NEG_Y] {
            let eye = site.pos + offset * edge;
            let g0 = geo_sample(world, eye);
            if g0.lait_shelter < 0.35 || g0.is_water {
                continue;
            }
            if !is_dry_buildable_site(world, eye, 32.0) {
                continue;
            }

            // Measure protective eastern cliff wall rise immediately east (+X) of the village!
            let mut max_east_z = g0.height;
            for step_e in [90.0, 145.0, 195.0, 250.0] {
                let ge = geo_sample(world, eye + DVec2::new(step_e, 0.0));
                max_east_z = max_east_z.max(ge.height);
            }
            let east_cliff_rise = max_east_z - g0.height;
            if east_cliff_rise < 20.0 {
                continue;
            }

            // Probe surrounding basin (within 210 m for immediate vista + 340 m for river valley)
            // for verified calm river water, floodplain, and terraced farms!
            let mut near_water_hits = 0u32;
            let mut river_valley_hits = 0u32;
            let mut farm_hits = 0u32;
            let mut near_macro_river = 0.0f32;
            let mut calm_river_bonus = 0.0f32;
            let mut min_water_z = f32::MAX;
            let mut max_water_z = f32::MIN;

            for dy_p in [-210.0, -140.0, -70.0, 0.0, 70.0, 140.0, 210.0] {
                for dx_p in [-240.0, -170.0, -100.0, -45.0, 45.0, 110.0] {
                    let p = eye + DVec2::new(dx_p, dy_p);
                    let gp = geo_sample(world, p);
                    if gp.ground == Ground::PurelakeWater {
                        min_water_z = min_water_z.min(gp.height);
                        max_water_z = max_water_z.max(gp.height);
                        if dx_p * dx_p + dy_p * dy_p <= 215.0 * 215.0 {
                            near_water_hits += 1;
                        }
                        if gp.water_flow < 0.25 {
                            calm_river_bonus = 18.0;
                        }
                    }
                    if gp.floodplain > 0.12 {
                        river_valley_hits += 1;
                    }
                    near_macro_river = near_macro_river.max(gp.floodplain);
                    if !gp.is_water && (gp.lait_shelter > 0.25 || gp.floodplain > 0.18) {
                        farm_hits += 1;
                    }
                }
            }
            // Require BOTH immediate water AND a genuine verified river valley beside the lait!
            if near_water_hits < 2 || river_valley_hits < 2 {
                continue;
            }
            // Village must sit gently ABOVE the nearby river (never below a perched water shelf!),
            // sloping naturally down to the calm river surface (`+1.0 m .. +22.0 m`).
            if g0.height < max_water_z + 1.0 || g0.height > min_water_z + 22.0 {
                continue;
            }

            // Extra bonus when this river-valley lait sits near a verified Strahler confluence!
            let near_conf = conf_pts
                .iter()
                .any(|&cp| cp.distance_squared(eye) < 1_800.0 * 1_800.0);
            let conf_bonus = if near_conf { 45.0 } else { 0.0 };

            let village_bonus = if site.kind == SettlementKind::Village {
                32.0
            } else {
                12.0
            };
            let score = east_cliff_rise.min(46.0) * 1.4
                + (near_water_hits.min(12) as f32) * 16.0
                + (river_valley_hits.min(14) as f32) * 12.0
                + near_macro_river * 120.0
                + calm_river_bonus
                + conf_bonus
                + (farm_hits.min(14) as f32) * 2.5
                + g0.lait_shelter * 22.0
                + village_bonus;

            if score > best_score {
                best_score = score;
                best_xy = eye;
            }
        }
    }

    let z = crate::sample_height(world, best_xy);
    (best_xy, z)
}

/// Find a scenic verified Strahler tributary confluence in Roshar (preferring a prominent
/// Strahler 2+ tributary joining a Strahler 3+ parent river on clear land in Alethkar/Veden/Makabak).
///
/// Returns `(world_xy, water_z)`.
pub fn find_river_confluence_vista(world: &WorldPack) -> Option<(DVec2, f32)> {
    let mut best_score = f32::NEG_INFINITY;
    let mut best: Option<(DVec2, f32)> = None;

    for riv in &world.rivers {
        let roshar_pack::RiverMouth::Confluence(p_idx) = riv.mouth else {
            continue;
        };
        let Some(parent) = world.rivers.get(p_idx as usize) else {
            continue;
        };
        let Some(&conf_raw) = riv.points.last() else {
            continue;
        };
        let Some(&conf_z) = riv.heights_m.last() else {
            continue;
        };
        if !(20.0..=1_400.0).contains(&conf_z) {
            continue;
        }
        let (_, biome, _, _, _) = world.sample_macro_cell(conf_raw);
        if matches!(
            biome,
            Biome::Ocean | Biome::Purelake | Biome::MistedMountains | Biome::TowerMountains
        ) {
            continue;
        }
        let conf_xy = conf_raw;

        let trib_w = riv.widths_m.last().copied().unwrap_or(riv.width_m);
        let parent_w = parent.width_m;
        let biome_bonus = match biome {
            Biome::AlethiHeartland | Biome::VedenHighlands => 35.0,
            Biome::Shinovar | Biome::MakabakSteppe => 25.0,
            _ => 10.0,
        };
        let score = (riv.strahler as f32) * 28.0
            + (parent.strahler as f32) * 20.0
            + trib_w.min(90.0) * 0.6
            + parent_w.min(180.0) * 0.25
            + biome_bonus;

        if score > best_score {
            best_score = score;
            best = Some((conf_xy, conf_z));
        }
    }

    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outer_terraces_survive_narrowing_a_tile() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        let capital = world
            .settlements
            .iter()
            .find(|s| s.kind == SettlementKind::Capital && planned_city(&world, s.pos).is_none())
            .unwrap();
        let p = capital.pos + DVec2::X * (3.8 * capital.kind.radius_m() as f64);
        let full = ZoneHabContext::for_bounds(&world, capital.pos, p, false);
        let local = ZoneHabContext::for_bounds(&world, p, p, false);
        for ctx in [local, full.narrowed(p, p)] {
            assert!(ctx.sites.iter().any(|s| s.pos == capital.pos));
        }
    }

    #[test]
    fn only_authored_places_stand_in_the_shattered_plains() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        let base = land(&world).base().unwrap();
        let centre = world.terrain.shattered_center;
        // The western rim, where the warcamps push the population up, and the centre.
        for (at, half) in [
            (centre + DVec2::new(-117_000.0, 40_000.0), 14_000.0),
            (centre, 8_000.0),
        ] {
            let ctx = ZoneHabContext::for_bounds(&world, at - half, at + half, true);
            for s in ctx.sites.iter().filter(|s| !s.is_canonical) {
                let inside = base.chasms.inside(s.pos);
                assert!(
                    inside <= 0.004,
                    "{:?} in chasm country at {}",
                    s.kind,
                    s.pos
                );
            }
        }
        // The staging camps stand whole on level plateau tops.
        let camps = (world.spots.iter()).filter(|s| s.name.ends_with("Staging Camp"));
        let mut n = 0;
        for c in camps {
            n += 1;
            let level = geo_sample(&world, c.center).height;
            for k in 0..64 {
                let r = (k / 16 + 1) as f64 / 4.0 * (c.radius_m as f64 + 10.0);
                let p = c.center + DVec2::from_angle(k as f64 * TAU as f64 / 16.0) * r;
                let h = geo_sample(&world, p).height;
                assert!((h - level).abs() < 3.0, "{} drops {} m", c.name, level - h);
            }
        }
        assert_eq!(n, 4);
    }

    #[test]
    fn stilt_sites_need_water_under_the_entire_village() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        let village = |x, y| eval_proc_stilt_village(&world, x, y, &world.settlements);
        // Along the lake's west and south shores there are dry capes that the macro map counts as
        // lake, and islets under single houses.
        let mut n = 0;
        for y in (1_000..1_110).step_by(2) {
            for site in (1_255..1_500).filter_map(|x| village(x, y)) {
                n += 1;
                for (p, _, _) in stilt_plots(&site) {
                    for corner in [DVec2::ONE, -DVec2::ONE, DVec2::new(1.0, -1.0)] {
                        let z = crate::sample_height(&world, p + corner * 6.0);
                        assert!(z < PURELAKE_WATER_Z + 0.1, "house on land at {p}");
                    }
                }
            }
        }
        assert!(n > 100, "{n} villages");
    }

    #[test]
    fn purelake_villages_have_one_exposed_foundation_per_house() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        for name in ["Fu Abra", "Fu Ralis"] {
            let site = world
                .settlements
                .iter()
                .find(|s| s.name.starts_with(name))
                .unwrap();
            let origin = site.pos - DVec2::splat(240.0);
            let area = EmitArea {
                origin,
                size: 480.0,
                lod: 12,
            };
            let ctx = ZoneHabContext::for_objects(&world, origin, origin + 480.0);
            let mut solids = Vec::new();
            emit_habitation_solids(
                &world,
                area,
                &ctx,
                |p| crate::sample_height(&world, p),
                &mut solids,
            );

            let dwelling =
                |s: &Solid| s.shape == Shape::Dome && s.material != Material::StormlightGlass;
            let huts: Vec<_> = solids.iter().filter(|s| dwelling(s)).collect();
            let authored = world.spots.iter().find(|s| s.center == site.pos);
            let expected =
                authored.map_or(14, |sp| sp.solids.iter().filter(|s| dwelling(s)).count());
            assert_eq!(huts.len(), expected, "overlapping villages at {name}");
            for hut in huts {
                let ground = crate::sample_height(&world, origin + hut.pos.truncate().as_dvec2());
                assert_eq!(ground, PURELAKE_WATER_Z);
                let mut blocks = solids.iter().filter(|s| {
                    s.shape == Shape::Box
                        && s.pos.truncate() == hut.pos.truncate()
                        && s.half.x >= hut.half.x
                        && s.half.y >= hut.half.y
                });
                let block = blocks.next().expect("stone platform");
                assert!(blocks.next().is_none(), "duplicate platform at {name}");
                let top = block.pos.z + block.half.z;
                assert!(top > ground && block.pos.z - block.half.z <= ground);
                assert!(
                    hut.pos.z - hut.half.z <= top + 0.02,
                    "unseated dome at {name}"
                );
            }
        }
    }

    #[test]
    fn regional_arch_style_dispatch_and_vernacular_invariants() {
        assert_eq!(
            ArchStyle::from_site(Biome::StormCoast, 19),
            ArchStyle::Iriali
        );
        assert_eq!(
            ArchStyle::from_site(Biome::ReshiArchipelago, 20),
            ArchStyle::Reshi
        );
        assert_eq!(
            ArchStyle::from_site(Biome::StormCoast, 8),
            ArchStyle::Kharbranth
        );
        assert_eq!(
            ArchStyle::from_site(Biome::StormCoast, 9),
            ArchStyle::Thaylen
        );
        assert_eq!(
            ArchStyle::from_site(Biome::MakabakSteppe, 14),
            ArchStyle::Makabak
        );
        assert_eq!(
            ArchStyle::from_site(Biome::MakabakSteppe, 15),
            ArchStyle::Makabak
        );
        assert_eq!(
            ArchStyle::from_site(Biome::MakabakSteppe, 16),
            ArchStyle::Makabak
        );
        assert_eq!(ArchStyle::from_site(Biome::Shinovar, 17), ArchStyle::Shin);
        assert_eq!(
            ArchStyle::from_site(Biome::Purelake, 10),
            ArchStyle::Purelake
        );
        assert_eq!(
            ArchStyle::from_site(Biome::AlethiHeartland, 1),
            ArchStyle::Vorin
        );

        let origin = DVec2::ZERO;
        let max_xy = DVec2::splat(512.0);
        let center = DVec2::new(256.0, 256.0);

        // 1. Shinovar dwellings must NEVER use PaleLimestone (only Timber / OchrePlaster).
        let mut shin_solids = Vec::new();
        for i in 0..24u64 {
            emit_dwelling(
                center,
                50.0,
                1.0,
                ArchStyle::Shin,
                [0.9, 0.9, 0.9],
                splitmix64(i + 1),
                8,
                11,
                origin,
                max_xy,
                &mut shin_solids,
            );
        }
        assert!(!shin_solids.is_empty());
        assert!(
            shin_solids
                .iter()
                .all(|s| matches!(s.material, Material::Timber | Material::OchrePlaster)),
            "Shinovar dwellings must use Timber/OchrePlaster only, never PaleLimestone"
        );

        // 2. Shinovar shepherd hut uses Timber sheep fence + small sacred stone marker ring (no stone chull pen!).
        let shin_hut = SiteInfo {
            pos: center,
            kind: SettlementKind::ShepherdHut,
            radius_m: 34.0,
            base_z: 50.0,
            biome: Biome::Shinovar,
            nation_id: 17,
            arch_tint: [0.9, 0.85, 0.78],
            has_oathgate: false,
            seed: 42,
            is_canonical: false,
            lanes: [None, None],
        };
        let mut hut_solids = Vec::new();
        let mut flat_h = |_p: DVec2| 50.0f32;
        emit_shepherd_hut(
            &shin_hut,
            ArchStyle::Shin,
            EmitArea {
                origin,
                size: max_xy.x - origin.x,
                lod: 11,
            },
            origin,
            max_xy,
            &mut flat_h,
            &mut hut_solids,
        );
        assert!(
            hut_solids
                .iter()
                .any(|s| s.material == Material::Timber && s.shape == Shape::Cylinder),
            "expected wooden sheep fence posts in Shinovar shepherd hut"
        );
        assert!(
            hut_solids
                .iter()
                .any(|s| s.shape == Shape::Rock && s.material == Material::FieldStone),
            "expected respectful family sacred stone ring in Shinovar shepherd hut"
        );
        assert!(
            !hut_solids
                .iter()
                .any(|s| s.shape == Shape::Box && s.material == Material::FieldStone),
            "Shinovar shepherd hut must NEVER emit dry-stone Box chull pen walls"
        );

        // 3. Purelake village emits low rockbud Dome dwellings, moored Timber rafts, weir poles, and eastern storm-crevice walls!
        let pure_site = SiteInfo {
            pos: center,
            kind: SettlementKind::PurelakeStiltVillage,
            radius_m: 165.0,
            base_z: PURELAKE_WATER_Z,
            biome: Biome::Purelake,
            nation_id: 10,
            arch_tint: [0.84, 0.82, 0.76],
            has_oathgate: false,
            seed: 1015,
            is_canonical: true,
            lanes: [None, None],
        };
        let mut pure_solids = Vec::new();
        emit_purelake_stilt_village(
            &pure_site,
            EmitArea {
                origin,
                size: max_xy.x - origin.x,
                lod: 10,
            },
            origin,
            max_xy,
            &mut pure_solids,
        );
        assert!(
            pure_solids.iter().any(|s| s.shape == Shape::Dome
                && matches!(s.material, Material::CremStone | Material::FieldStone)),
            "expected low rockbud-domed stone dwellings in Purelake"
        );
        assert!(
            !pure_solids.iter().any(|s| s.shape == Shape::GableHouse),
            "Purelake must NOT emit tall pitched GableHouse stilt huts"
        );
        assert!(
            pure_solids
                .iter()
                .any(|s| s.shape == Shape::Cylinder && s.material == Material::Timber),
            "expected slender timber fishing weir poles in Purelake"
        );
        assert!(
            pure_solids
                .iter()
                .any(|s| s.shape == Shape::Rock && s.material == Material::FieldStone),
            "expected eastern paired stone storm-crevice walls in Purelake"
        );

        // 4. Iriali, Reshi, Kharbranth, Thaylen never emit Vorin StormWedges!
        for style in [
            ArchStyle::Iriali,
            ArchStyle::Reshi,
            ArchStyle::Kharbranth,
            ArchStyle::Thaylen,
        ] {
            let mut s_out = Vec::new();
            emit_dwelling(
                center,
                40.0,
                1.0,
                style,
                [0.9, 0.85, 0.75],
                0x1234_5678,
                8,
                10,
                origin,
                max_xy,
                &mut s_out,
            );
            assert!(!s_out.is_empty());
            assert!(
                !s_out.iter().any(|s| s.shape == Shape::StormWedge),
                "{style:?} must NOT emit Vorin StormWedge bunkers"
            );
        }

        // 5. Kasitor NW harbor bay mask excludes waterward bay points and allows dry SE city.
        assert!(in_kasitor_nw_bay(
            KASITOR_CENTER + DVec2::new(-320.0, 420.0)
        ));
        assert!(!in_kasitor_nw_bay(
            KASITOR_CENTER + DVec2::new(150.0, -150.0)
        ));
    }
}
