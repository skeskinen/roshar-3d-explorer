//! The named river network of the world pack, taken from the solved base terrain, and the
//! validator that checks every river against the finished ground.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use glam::DVec2;
use rayon::prelude::*;
use roshar_lore::terrain::DrawnRiver;
use roshar_lore::{WorldSource, nation_at};
use roshar_pack::{Biome, RiverMouth, RiverSpline, WorldPack};

use crate::base_terrain::{Surface, TerrainBase};
use crate::geology::{filter_warp_anchors, geo_sample_fast};
use crate::land::land;
use crate::noise::point_segment_dist_sq;

/// Purelake water surface elevation (metres).
pub const PURELAKE_WATER_Z: f32 = 1.2;

/// Summary returned by [`verify_world_hydrology`].
#[derive(Clone, Debug, Default)]
pub struct HydrologyReport {
    pub total_rivers: usize,
    /// Rivers of each Strahler order.
    pub count_by_strahler: [usize; 10],
    pub ocean_mouths: usize,
    pub purelake_mouths: usize,
    pub confluences: usize,
    pub chasm_mouths: usize,
    pub total_length_km: f64,
    pub max_slope: f32,
    /// Places where the finished ground was compared with the water level.
    pub ground_checks: usize,
    /// Median height of the banks over the water, metres.
    pub median_bank_m: f32,
}

impl fmt::Display for HydrologyReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let orders: Vec<String> = (1..self.count_by_strahler.len())
            .filter(|o| self.count_by_strahler[*o] > 0)
            .map(|o| format!("S{o}={}", self.count_by_strahler[o]))
            .collect();
        write!(
            f,
            "{} rivers ({}), mouths: {} ocean / {} Purelake / {} confluences / {} into chasms, \
             {:.0} km, steepest reach {:.3}, {} ground checks, banks {:.1} m above the water (median)",
            self.total_rivers,
            orders.join(", "),
            self.ocean_mouths,
            self.purelake_mouths,
            self.confluences,
            self.chasm_mouths,
            self.total_length_km,
            self.max_slope,
            self.ground_checks,
            self.median_bank_m,
        )
    }
}

/// River splines of the solved base, largest first, so a parent always precedes its tributaries.
pub fn rivers_from_base(base: &TerrainBase, source: &WorldSource) -> Vec<RiverSpline> {
    let lines = base.river_lines();
    let mut owner: HashMap<u32, usize> = HashMap::new();
    let mut parent = vec![None; lines.len()];
    for (i, l) in lines.iter().enumerate() {
        let (last, above) = l.nodes.split_last().expect("river with nodes");
        if l.swallowed {
            owner.entry(*last).or_insert(i);
        } else {
            parent[i] = owner.get(last).copied();
        }
        for n in above {
            owner.entry(*n).or_insert(i);
        }
    }
    // Two tributaries of equal order raise the order of the river below them.
    let mut best = vec![(0u8, 0u32); lines.len()];
    let mut order = vec![1u8; lines.len()];
    for i in (0..lines.len()).rev() {
        order[i] = match best[i] {
            (0, _) => 1,
            // The stem's own headwater counts as a first-order stream.
            (1, _) => 2,
            (o, 1) => o,
            (o, _) => o + 1,
        };
        if let Some(p) = parent[i] {
            match order[i].cmp(&best[p].0) {
                std::cmp::Ordering::Greater => best[p] = (order[i], 1),
                std::cmp::Ordering::Equal => best[p].1 += 1,
                std::cmp::Ordering::Less => {}
            }
        }
    }

    let mut rivers: Vec<RiverSpline> = lines
        .into_iter()
        .enumerate()
        .map(|(i, l)| {
            let last = *l.nodes.last().expect("river with nodes") as usize;
            RiverSpline {
                name: String::new(),
                width_m: l.widths.iter().fold(0.0, |a, b| f32::max(a, *b)),
                points: l.points,
                heights_m: l.levels,
                widths_m: l.widths,
                strahler: order[i],
                mouth: match (base.map.surface[last], parent[i]) {
                    (Surface::Sea | Surface::Lake, _) => RiverMouth::Ocean,
                    (Surface::Purelake, _) => RiverMouth::Purelake,
                    (Surface::Land, Some(p)) => RiverMouth::Confluence(p as u32),
                    (Surface::Land, None) => RiverMouth::Chasm,
                },
            }
        })
        .collect();
    name_rivers(&mut rivers, source);
    rivers
}

/// Project `p` onto a finalized `RiverSpline`, returning `(closest_xy, interp_z, interp_w, dist_m)`.
pub fn project_onto_river(riv: &RiverSpline, p: DVec2) -> (DVec2, f32, f32, f64) {
    let mut best_d2 = f64::MAX;
    let mut best_xy = riv.points[0];
    let mut best_z = riv.heights_m[0];
    let mut best_w = riv.widths_m[0];

    for i in 0..riv.points.len().saturating_sub(1) {
        let a = riv.points[i];
        let b = riv.points[i + 1];
        let (d2, t) = point_segment_dist_sq(p, a, b);
        if d2 < best_d2 {
            best_d2 = d2;
            best_xy = a + (b - a) * t;
            let tf = t as f32;
            best_z = riv.heights_m[i] + (riv.heights_m[i + 1] - riv.heights_m[i]) * tf;
            best_w = riv.widths_m[i] + (riv.widths_m[i + 1] - riv.widths_m[i]) * tf;
        }
    }
    (best_xy, best_z, best_w, best_d2.sqrt())
}

/// The river that follows a drawn one most closely, if any does.
fn follower(rivers: &[RiverSpline], drawn: &DrawnRiver) -> Option<usize> {
    let mean = |r: &RiverSpline| {
        let d = drawn.points_km.iter();
        d.map(|p| project_onto_river(r, *p * 1_000.0).3)
            .sum::<f64>()
            / drawn.points_km.len() as f64
    };
    (rivers.iter().enumerate())
        .filter(|(_, r)| r.name.is_empty())
        .map(|(i, r)| (i, mean(r)))
        .filter(|(_, d)| *d < 25_000.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Name rivers after the ones drawn on the map, then after their parent or nation.
fn name_rivers(rivers: &mut [RiverSpline], source: &WorldSource) {
    for drawn in &source.terrain.rivers {
        if let Some(i) = follower(rivers, drawn) {
            rivers[i].name = format!("{} River", drawn.name);
        }
    }
    let mut tributaries = vec![0u32; rivers.len()];
    let mut per_nation: BTreeMap<String, u32> = BTreeMap::new();
    for i in 0..rivers.len() {
        if !rivers[i].name.is_empty() {
            continue;
        }
        rivers[i].name = if let RiverMouth::Confluence(p) = rivers[i].mouth {
            let p = p as usize;
            tributaries[p] += 1;
            let base = rivers[p].name.trim_end_matches(" River");
            let kind = match rivers[i].strahler {
                1 => "Fork",
                2 => "Branch",
                _ => "Tributary",
            };
            format!("{base} {kind} {}", tributaries[p])
        } else {
            let id = nation_at(
                &source.nations,
                rivers[i].points[rivers[i].points.len() / 2],
            );
            let nation = (source.nations.iter())
                .find(|n| n.id == id && n.primary_biome != Biome::Ocean)
                .map_or("Roshar", |n| n.name.as_str());
            let kind = match (rivers[i].mouth, rivers[i].strahler) {
                (RiverMouth::Purelake, _) => "Purelake Stream",
                (_, 1) => "Stream",
                (_, 2) => "Water",
                _ => "River",
            };
            let k = per_nation.entry(nation.to_owned()).or_insert(0);
            *k += 1;
            match *k {
                1 => format!("{nation} {kind}"),
                k => format!("{nation} {kind} {k}"),
            }
        };
    }
}

/// Check every river of the pack:
/// - levels never rise downstream and end at the sea, the Purelake, a parent river or a chasm;
/// - a tributary meets its parent at the same place and level, without cycles;
/// - on the finished ground the channel holds water at the river's level, and both banks stand
///   above it.
pub fn verify_world_hydrology(world: &WorldPack) -> Result<HydrologyReport, String> {
    let n = world.rivers.len();
    let mut report = HydrologyReport {
        total_rivers: n,
        ..Default::default()
    };
    let mut errors: Vec<String> = Vec::new();
    for (i, r) in world.rivers.iter().enumerate() {
        let mut fail = |what: String| errors.push(format!("river[{i}] '{}': {what}", r.name));
        let len = r.points.len();
        if len < 2 || r.heights_m.len() != len || r.widths_m.len() != len || r.strahler == 0 {
            fail(format!("malformed ({len} points)"));
            continue;
        }
        report.count_by_strahler[(r.strahler as usize).min(9)] += 1;
        let finite = |v: &f32| v.is_finite() && *v >= 0.0;
        if !(r.points.iter().all(|p| p.is_finite())
            && r.heights_m.iter().all(finite)
            && r.widths_m.iter().all(|w| (10.0..=1_000.0).contains(w)))
        {
            fail("non-finite or absurd vertex".into());
        }
        for k in 1..len {
            let ds = r.points[k].distance(r.points[k - 1]);
            let dz = r.heights_m[k - 1] - r.heights_m[k];
            report.total_length_km += ds * 1e-3;
            report.max_slope = report.max_slope.max(dz / ds.max(1.0) as f32);
            if dz < -0.011 {
                fail(format!("rises {:.2} m at vertex {k}", -dz));
            }
        }
        let (end, level) = (r.points[len - 1], r.heights_m[len - 1]);
        let water = land(world).base().map_or(0.0, |b| b.water_level(end));
        // The last vertex stands on the shore, up to a shallow step above the water.
        let drop = level - water;
        match r.mouth {
            RiverMouth::Ocean => {
                report.ocean_mouths += 1;
                if !(-0.3..=1.5).contains(&drop) {
                    fail(format!("ends {drop:.1} m above the sea or lake"));
                }
            }
            RiverMouth::Purelake => {
                report.purelake_mouths += 1;
                if !(-0.3..=1.5).contains(&drop) {
                    fail(format!("ends {drop:.1} m above the Purelake"));
                }
            }
            RiverMouth::Chasm => report.chasm_mouths += 1,
            RiverMouth::Confluence(p) => {
                report.confluences += 1;
                // Parents come first in the pack, which also rules out cycles.
                if p as usize >= i {
                    fail(format!("parent {p} does not precede it"));
                    continue;
                }
                let (_, parent_level, _, dist) = project_onto_river(&world.rivers[p as usize], end);
                if dist > 250.0 || (level - parent_level).abs() > 1.0 {
                    fail(format!(
                        "misses its parent by {dist:.0} m and {:.2} m in level",
                        level - parent_level
                    ));
                }
            }
        }
    }

    if land(world).base().is_some() {
        let mut banks: Vec<f32> = Vec::new();
        for (e, b) in (world.rivers.par_iter())
            .map(|r| check_ground(world, r))
            .collect::<Vec<_>>()
        {
            errors.extend(e);
            banks.extend(b);
        }
        report.ground_checks = banks.len();
        banks.sort_unstable_by(f32::total_cmp);
        report.median_bank_m = banks.get(banks.len() / 2).copied().unwrap_or(0.0);
    }
    if !errors.is_empty() {
        let shown = errors[..errors.len().min(12)].join("\n  - ");
        return Err(format!("{} river violation(s):\n  - {shown}", errors.len()));
    }
    Ok(report)
}

/// Compare the finished ground with the water of one river at its vertices. Returns violations and
/// the height of every bank that is not water itself.
fn check_ground(world: &WorldPack, r: &RiverSpline) -> (Vec<String>, Vec<f32>) {
    let base = land(world).base().expect("checked by the caller");
    let (mut errors, mut banks) = (Vec::new(), Vec::new());
    for k in 1..r.points.len() - 1 {
        let p = r.points[k];
        let anchors = filter_warp_anchors(world, p, p);
        let g = geo_sample_fast(world, p, &anchors);
        // Mouths and authored bays are the sea's business.
        if g.shore_m < 300.0 || g.is_water && g.shore_sdf_m < 0.0 {
            continue;
        }
        let t = base.sample(p, 0.5);
        if !g.is_water || (g.height - t.river_level).abs() > 0.05 {
            errors.push(format!(
                "'{}' at ({:.0}, {:.0}): no water in the channel (ground {:.1}, level {:.1})",
                r.name, p.x, p.y, g.height, t.river_level
            ));
            continue;
        }
        let along = (r.points[k + 1] - r.points[k - 1]).normalize_or(DVec2::X);
        for side in [along.perp(), -along.perp()] {
            // Step outwards to the first dry ground.
            let start = r.widths_m[k] as f64 * 0.4;
            let bank = (0..60)
                .map(|s| p + side * (start + 8.0 * s as f64))
                .map(|at| (at, geo_sample_fast(world, at, &anchors)))
                .find(|(_, b)| !b.is_water);
            // Close to its end a river may run along the lip of the chasm it falls into.
            if let Some((at, b)) = bank
                && base.chasms.sample(at, 0.5).depth_m <= 3.0
            {
                banks.push(b.height - g.height);
                // The water beside it: where rivers meet, it is not quite level across the channel.
                let water = base.sample(at, 0.5).river_level.min(g.height);
                if b.height < water - 0.3 {
                    errors.push(format!(
                        "'{}' at ({:.0}, {:.0}): bank {:.1} below the water at {:.1}",
                        r.name, p.x, p.y, b.height, water
                    ));
                }
            }
        }
    }
    (errors, banks)
}
