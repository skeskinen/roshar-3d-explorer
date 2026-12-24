//! The terrain surface as dense texel lattices, for baking render tiles.
//!
//! This is the only place where tile baking touches the generator: a caller names a detail level
//! and a rectangle of that level's global texel lattice and gets heights, materials, shore distance
//! and macro weights back. Everything depends on world position and level alone, so two tiles that
//! ask for the same texel always get the same bits, whichever rectangle it came from.
//!
//! Most texels are interpolated. Each 4 x 4 cell is evaluated in full at its corners and centre; if
//! the terrain is smooth we interpolate the natural surface between them. The fine noise octaves
//! and habitation are still applied at each texel, so a lane can run across a smooth patch without
//! requiring another full geological evaluation of the whole patch.

use glam::DVec2;
use roshar_pack::{Biome, Ground, REGION_SIZE_M, WorldPack};

use crate::{
    biology,
    cover::{self, Tone},
    geology,
    geology::GeoSample,
    habitation::{self, ZoneHabContext},
    noise::grad_noise2_grid,
};

/// Finest level of render tiles (0.5 m texels).
pub const TILE_MAX_LOD: u8 = 12;
/// Texels along one edge of a tile at LOD 1 and finer.
pub const TILE_TEXELS: u32 = 128;
/// Texels along one edge of a LOD 0 region.
pub const REGION_TEXELS: u32 = 64;
/// Edge of one adaptive cell in texels. Requests are aligned to it.
pub const SURFACE_CELL: usize = 4;

/// Interpolated heights may differ from the exact ones by about this many texels.
const TOLERANCE: f32 = 0.10;

/// ... and colours by this much.
const TONE_TOLERANCE: f32 = 0.012;

/// Texels per tile edge at a level.
pub fn tile_texels(lod: u8) -> u32 {
    if lod == 0 { REGION_TEXELS } else { TILE_TEXELS }
}

/// Spacing of the global texel lattice of a level, in metres.
pub fn texel_m(lod: u8) -> f64 {
    REGION_SIZE_M / (1u64 << lod) as f64 / tile_texels(lod) as f64
}

/// Row-major texel attributes, `width x height`.
#[derive(Default)]
pub struct Surface {
    pub width: usize,
    pub height: usize,
    /// Metres; the seabed is negative.
    pub z: Vec<f32>,
    pub ground: Vec<Ground>,
    pub biome: Vec<Biome>,
    /// Signed distance to the shoreline in metres (positive in water), clamped to +-16.
    pub shore_m: Vec<f32>,
    pub flow: Vec<f32>,
    pub wetness: Vec<f32>,
    pub canopy: Vec<f32>,
    pub population: Vec<f32>,
    pub storm: Vec<f32>,
    /// Share of chasm country lying in chasms, averaged over the texel.
    pub chasm: Vec<f32>,
    /// Colour and character of the ground, blended across natural borders.
    pub tone: Vec<Tone>,
    /// Share of cells that needed full evaluation.
    pub refined: f32,
}

#[derive(Clone, Copy)]
struct Probe {
    geo: GeoSample,
    /// Height without the fine octaves that are added per texel.
    base: f32,
    canopy: f32,
    population: f32,
}

impl Probe {
    fn interpolate(q: [&Self; 4], near: &Self, fx: f32, fy: f32, fine: f32) -> Self {
        let tones = q.map(|p| p.geo.tone.to_array());
        let lerp = |[a, b, c, d]: [f32; 4]| {
            let lo = a + (b - a) * fx;
            lo + (c + (d - c) * fx - lo) * fy
        };
        let mut p = *near;
        p.canopy = lerp(q.map(|c| c.canopy));
        p.population = lerp(q.map(|c| c.population));
        let g = &mut p.geo;
        g.height = lerp(q.map(|c| c.base)) + lerp(q.map(|c| c.geo.micro)) * fine;
        g.chasm = lerp(q.map(|c| c.geo.chasm));
        g.slope = lerp(q.map(|c| c.geo.slope));
        g.wetness = lerp(q.map(|c| c.geo.wetness));
        g.floodplain = lerp(q.map(|c| c.geo.floodplain));
        g.lait_shelter = lerp(q.map(|c| c.geo.lait_shelter));
        g.shore_sdf_m = lerp(q.map(|c| c.geo.shore_sdf_m.clamp(-16.0, 16.0)));
        g.water_flow = lerp(q.map(|c| c.geo.water_flow));
        g.macro_sample.storm = lerp(q.map(|c| c.geo.macro_sample.storm));
        g.tone = Tone::from_array(std::array::from_fn(|s| {
            lerp(std::array::from_fn(|k| tones[k][s]))
        }));

        p
    }

    /// Check the centre and the four edge midpoints against their
    /// predictions. When the error is small at four texels the half-size
    /// interpolant is usually accurate to about a quarter of that.
    fn can_subdivide(q: [&Self; 9], t: f32) -> bool {
        let m = &q[4].geo;
        if q.iter().any(|p| {
            let g = &p.geo;
            (g.ground != m.ground && !(cover::is_blended(g.ground) && cover::is_blended(m.ground)))
                || g.shore_sdf_m.abs() < (4.0 * t).min(15.9)
                || (g.micro - m.micro).abs() >= 0.05
                || (g.chasm - m.chasm).abs() > 0.01
        }) {
            return false;
        }
        [
            (0, 1, 2),
            (3, 4, 5),
            (6, 7, 8),
            (0, 3, 6),
            (1, 4, 7),
            (2, 5, 8),
        ]
        .into_iter()
        .all(|(a, b, c)| {
            let (a, b, c) = (q[a], q[b], q[c]);
            (b.base - 0.5 * (a.base + c.base)).abs() <= 0.32 * t
                && (b.geo.tone.rgb - 0.5 * (a.geo.tone.rgb + c.geo.tone.rgb))
                    .abs()
                    .max_element()
                    < 0.03
        })
    }
}

/// Clip busy road and settlement lists once per patch, instead of testing
/// every segment in the whole tile at every texel. Keep sparse lists intact.
struct HabGrid<'a> {
    min: DVec2,
    scale: DVec2,
    patches: Vec<ZoneHabContext<'a>>,
}

impl<'a> HabGrid<'a> {
    const N: usize = 8;

    fn new(hab: &ZoneHabContext<'a>, min: DVec2, max: DVec2) -> Option<Self> {
        let work = hab.sites.len() * 2 + hab.roads.iter().map(|r| r.points.len()).sum::<usize>();
        if work < 6 || (max - min).min_element() < 256.0 {
            return None;
        }
        let step = (max - min) / Self::N as f64;
        let patches = (0..Self::N * Self::N)
            .map(|i| {
                let p = min + DVec2::new((i % Self::N) as f64, (i / Self::N) as f64) * step;
                hab.narrowed(p, p + step)
            })
            .collect();
        Some(Self {
            min,
            scale: step.recip(),
            patches,
        })
    }

    fn at(&self, xy: DVec2) -> &ZoneHabContext<'a> {
        let p = (xy - self.min) * self.scale;
        let limit = Self::N - 1;
        &self.patches[(p.y as usize).min(limit) * Self::N + (p.x as usize).min(limit)]
    }
}

struct Evaluator<'a> {
    world: &'a WorldPack,
    anchors: Vec<geology::WarpAnchor>,
    hab: ZoneHabContext<'a>,
    grid: Option<HabGrid<'a>>,
    texel: f64,
    macro_cover: bool,
    chasms: Option<&'a crate::base_terrain::ChasmField>,
}

impl<'a> Evaluator<'a> {
    fn new(world: &'a WorldPack, lod: u8, min: DVec2, max: DVec2) -> Self {
        let texel = texel_m(lod);
        let anchors = geology::filter_warp_anchors(world, min, max);
        let hab = ZoneHabContext::for_bounds(world, min, max, habitation::Wild::at(lod));
        let grid = HabGrid::new(&hab, min, max);
        let chasms = crate::land::land(world).base().map(|b| &b.chasms);
        Self {
            world,
            chasms,
            anchors,
            hab,
            grid,
            texel,
            macro_cover: lod <= 4,
        }
    }

    fn probe(&self, xy: DVec2, geo: GeoSample, fine: f32) -> Probe {
        let canopy = biology::compute_canopy(
            self.world.seed,
            xy,
            &geo,
            geo.ground,
            false,
            self.texel as f32,
        );
        let m = &geo.macro_sample;
        Probe {
            base: geo.height - geo.micro * fine,
            canopy: canopy as f32 / 255.0,
            population: m
                .people
                .max(m.pop * crate::noise::smoothstep(0.72, 0.90, m.pop)),
            geo,
        }
    }

    fn put(&self, out: &mut Surface, i: usize, xy: DVec2, p: &Probe) {
        let g = &p.geo;
        let ctx = self.grid.as_ref().map_or(&self.hab, |grid| grid.at(xy));
        let h = habitation::apply_habitation_mod(xy, g, ctx);
        out.z[i] = h.height;
        out.ground[i] = h.ground;
        out.biome[i] = g.biome;
        out.shore_m[i] = h.shore_sdf_m;
        out.flow[i] = h.water_flow;
        out.wetness[i] = h.wetness;
        out.canopy[i] = if h.cleared || h.ground != g.ground {
            biology::compute_canopy(
                self.world.seed,
                xy,
                g,
                h.ground,
                h.cleared,
                self.texel as f32,
            ) as f32
                / 255.0
        } else {
            p.canopy
        };
        out.population[i] = p.population;
        out.storm[i] = g.macro_sample.storm;
        out.chasm[i] = g.chasm;
        out.tone[i] = if h.ground == g.ground {
            g.tone
        } else {
            g.tone.covered(h.ground)
        };
    }
}

/// Sample `cells_x x cells_y` cells of `SURFACE_CELL` texels starting at texel (`x0`, `y0`) of the
/// level's global lattice; both must be multiples of `SURFACE_CELL`. `None` when `cancelled` turned
/// true along the way.
pub fn sample_surface(
    world: &WorldPack,
    lod: u8,
    (x0, y0): (i64, i64),
    (cells_x, cells_y): (usize, usize),
    cancelled: &dyn Fn() -> bool,
) -> Option<Surface> {
    const K: usize = SURFACE_CELL;
    assert!(x0 % K as i64 == 0 && y0 % K as i64 == 0);
    let texel = texel_m(lod);
    let (w, h) = (cells_x * K, cells_y * K);
    // Includes the closing row and column of cell corners.
    let (fw, fh) = (w + 1, h + 1);
    let at = |x: i64, y: i64| DVec2::new(x as f64, y as f64) * texel;
    let min = at(x0, y0);
    let max = at(x0 + w as i64, y0 + h as i64);
    let ev = Evaluator::new(world, lod, min, max);

    // Fine octaves, exact at every texel.
    let mut fine = vec![0.0f32; fw * fh];
    {
        let px: Vec<f64> = (0..fw as i64).map(|i| (x0 + i) as f64 * texel).collect();
        let py: Vec<f64> = (0..fh as i64).map(|i| (y0 + i) as f64 * texel).collect();
        let mut octave = vec![0.0f32; fw * fh];
        for &(wl, amp, seed) in geology::MICRO_RELIEF.iter() {
            let k = amp * geology::nyquist_weight(wl as f32, texel as f32);
            if k > 0.001 * amp {
                grad_noise2_grid(world.seed ^ seed, &px, &py, 1.0 / wl, &mut octave);
                fine.iter_mut().zip(&octave).for_each(|(f, o)| *f += o * k);
            }
        }
    }
    if cancelled() {
        return None;
    }

    let steps = |start: i64, n: usize| -> Vec<f64> {
        (0..n)
            .map(|i| (start + (i * K) as i64) as f64 * texel)
            .collect()
    };
    let lattice = |offset: usize, nx: usize, ny: usize| {
        let mut out = Vec::with_capacity(nx * ny);
        let o = offset as i64;
        geology::for_each_geo_sample(
            world,
            &steps(x0 + o, nx),
            &steps(y0 + o, ny),
            &ev.anchors,
            texel as f32,
            ev.macro_cover,
            |xy, g| {
                let i = out.len();
                let f = fine[(i / nx * K + offset) * fw + i % nx * K + offset];
                out.push(ev.probe(xy, *g, f));
            },
        );
        out
    };
    let corners = lattice(0, cells_x + 1, cells_y + 1);
    if cancelled() {
        return None;
    }
    let mids = lattice(K / 2, cells_x, cells_y);

    let n = w * h;
    let mut out = Surface {
        width: w,
        height: h,
        z: vec![0.0; n],
        ground: vec![Ground::Ocean; n],
        biome: vec![Biome::Ocean; n],
        shore_m: vec![0.0; n],
        flow: vec![0.0; n],
        wetness: vec![0.0; n],
        canopy: vec![0.0; n],
        population: vec![0.0; n],
        storm: vec![0.0; n],
        chasm: vec![0.0; n],
        tone: vec![Tone::default(); n],
        refined: 0.0,
    };
    // A rough cell adds the four edge midpoints. Adjacent rough cells
    // share them, but the decision to split a cell depends only on itself.
    let mut edges = vec![None; cells_x];
    let mut refined = 0usize;
    let mut rough = vec![false; cells_x];
    let t = texel as f32;
    for cy in 0..cells_y {
        if cancelled() {
            return None;
        }
        for cx in 0..cells_x {
            let q = |dx: usize, dy: usize| &corners[(cy + dy) * (cells_x + 1) + cx + dx];
            let q = [q(0, 0), q(1, 0), q(0, 1), q(1, 1)];
            let m = &mids[cy * cells_x + cx];
            // Natural borders are blended in the tone, so only a sharp change needs a closer look.
            let rgb =
                (q[0].geo.tone.rgb + q[1].geo.tone.rgb + q[2].geo.tone.rgb + q[3].geo.tone.rgb)
                    * 0.25;
            let same = q.iter().all(|c| {
                (c.geo.ground == m.geo.ground
                    || cover::is_blended(c.geo.ground) && cover::is_blended(m.geo.ground))
                    && (c.geo.micro - m.geo.micro).abs() < 0.05
            }) && (rgb - m.geo.tone.rgb).abs().max_element() < TONE_TOLERANCE;
            let shore = q
                .iter()
                .any(|c| c.geo.shore_sdf_m.abs() < (6.0 * t).min(15.9));
            let bend = (0.25 * (q[0].base + q[1].base + q[2].base + q[3].base) - m.base).abs()
                + (q[0].base + q[3].base - q[1].base - q[2].base).abs() * 0.25;
            let centre = at(x0 + (cx * K + K / 2) as i64, y0 + (cy * K + K / 2) as i64);
            // Do not miss a crack between probes. At 256 m and above the
            // fine network has faded almost entirely to its regional mean.
            let fractured =
                (4.0..256.0).contains(&t) && ev.chasms.is_some_and(|c| c.inside(centre) > 0.004);
            rough[cx] = !same || fractured || shore || bend > TOLERANCE * t;
            if rough[cx] {
                continue;
            }
            edges[cx] = None;
            for j in 0..K {
                for i in 0..K {
                    let (px, py) = (cx * K + i, cy * K + j);
                    let xy = at(x0 + px as i64, y0 + py as i64);
                    let index = py * w + px;
                    if i + j == 0 || (i, j) == (K / 2, K / 2) {
                        ev.put(&mut out, index, xy, if i == 0 { q[0] } else { m });
                        continue;
                    }
                    let near = if i % 3 + j % 3 == 0 {
                        q[i / 3 + j / 3 * 2]
                    } else {
                        m
                    };
                    let p = Probe::interpolate(
                        q,
                        near,
                        i as f32 * 0.25,
                        j as f32 * 0.25,
                        fine[py * fw + px],
                    );
                    ev.put(&mut out, index, xy, &p);
                }
            }
        }
        // Neighbouring rough cells are evaluated together, which shares noise lattice setup.
        let mut cx = 0;
        while cx < cells_x {
            let start = cx;
            while cx < cells_x && rough[cx] {
                cx += 1;
            }
            if cx == start {
                cx += 1;
                continue;
            }
            let nx = (cx - start) * K;
            let xs: Vec<f64> = (0..=nx)
                .map(|i| (x0 + (start * K + i) as i64) as f64 * texel)
                .collect();
            let ys: [f64; K + 1] =
                std::array::from_fn(|j| (y0 + (cy * K + j) as i64) as f64 * texel);
            let grid = geology::NoiseGrid::new(world.seed, &xs, &ys, t);
            let mut left = None;
            for k in start..cx {
                let x = (k - start) * K;
                let sample = |i: usize, j: usize| {
                    let xy = DVec2::new(xs[x + i], ys[j]);
                    let g = grid.point(j * (nx + 1) + x + i).sample(
                        world,
                        xy,
                        &ev.anchors,
                        t,
                        ev.macro_cover,
                    );
                    ev.probe(xy, g, fine[(cy * K + j) * fw + k * K + i])
                };
                let south = edges[k].unwrap_or_else(|| sample(2, 0));
                let west = left.unwrap_or_else(|| sample(0, 2));
                let north = sample(2, K);
                let east = sample(K, 2);
                edges[k] = Some(north);
                left = Some(east);
                let c = |dx: usize, dy: usize| &corners[(cy + dy) * (cells_x + 1) + k + dx];
                let mid = &mids[cy * cells_x + k];
                let q = [
                    c(0, 0),
                    &south,
                    c(1, 0),
                    &west,
                    mid,
                    &east,
                    c(0, 1),
                    &north,
                    c(1, 1),
                ];
                let half = Probe::can_subdivide(q, t);
                if !half {
                    refined += 1;
                }
                for (j, &y) in ys.iter().take(K).enumerate() {
                    for i in 0..K {
                        let xy = DVec2::new(xs[x + i], y);
                        let (px, py) = (k * K + i, cy * K + j);
                        let index = py * w + px;
                        let a = i / 2 + j / 2 * 3;
                        let point;
                        let probe = if i % 2 == 0 && j % 2 == 0 {
                            q[a]
                        } else if half {
                            let sub = [q[a], q[a + 1], q[a + 3], q[a + 4]];
                            point = Probe::interpolate(
                                sub,
                                mid,
                                (i % 2) as f32 * 0.5,
                                (j % 2) as f32 * 0.5,
                                fine[py * fw + px],
                            );
                            &point
                        } else {
                            point = sample(i, j);
                            &point
                        };
                        ev.put(&mut out, index, xy, probe);
                    }
                }
            }
        }
    }
    out.refined = refined as f32 / (cells_x * cells_y) as f32;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worlds() -> Vec<WorldPack> {
        let mut v = vec![crate::tests::synthetic_world()];
        v.extend(crate::tests::real_world().cloned());
        v
    }

    fn full(world: &WorldPack, lod: u8, x0: i64, y0: i64, n: i64) -> Vec<(f32, glam::Vec3)> {
        let t = texel_m(lod);
        let (a, b) = (
            DVec2::new(x0 as f64, y0 as f64) * t,
            DVec2::new((x0 + n) as f64, (y0 + n) as f64) * t,
        );
        let ev = Evaluator::new(world, lod, a, b);
        let xs: Vec<f64> = (0..n).map(|i| (x0 + i) as f64 * t).collect();
        let ys: Vec<f64> = (0..n).map(|i| (y0 + i) as f64 * t).collect();
        let mut out = vec![];
        geology::for_each_geo_sample(
            world,
            &xs,
            &ys,
            &ev.anchors,
            t as f32,
            ev.macro_cover,
            |xy, g| {
                let h = habitation::apply_habitation_mod(xy, g, &ev.hab);
                let tone = if h.ground == g.ground {
                    g.tone
                } else {
                    g.tone.covered(h.ground)
                };
                out.push((h.height, tone.rgb));
            },
        );
        out
    }

    #[test]
    fn clipped_and_full_road_paint_agree() {
        let Some(world) = crate::tests::real_world() else {
            return;
        };
        let mut checked = 0;
        for road in &world.roads {
            // Centre a patch boundary exactly on a road, not just near it.
            for &p in road.points.iter().step_by(100) {
                let (min, max) = (p - 8192.0, p + 8192.0);
                let wide = ZoneHabContext::for_bounds(world, min, max, habitation::Wild::None);
                let Some(grid) = HabGrid::new(&wide, min, max) else {
                    continue;
                };
                for delta in [-8.0, -3.0, 0.0, 3.0, 8.0] {
                    let xy = p + DVec2::splat(delta);
                    let g = geology::geo_sample(world, xy);
                    assert_eq!(
                        habitation::apply_habitation_mod(xy, &g, grid.at(xy)),
                        habitation::apply_habitation_mod(xy, &g, &wide),
                        "{} at {xy}",
                        road.name
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 100);
    }

    #[test]
    fn overlapping_requests_agree_bit_for_bit() {
        for world in worlds() {
            for (i, s) in world.settlements.iter().enumerate().step_by(3) {
                let lod = (i % 13) as u8;
                let t = texel_m(lod);
                let x = (s.pos.x / t) as i64 / 4 * 4;
                let y = (s.pos.y / t) as i64 / 4 * 4;
                let a = sample_surface(&world, lod, (x, y), (12, 12), &|| false).unwrap();
                let b = sample_surface(&world, lod, (x + 32, y - 16), (12, 12), &|| false).unwrap();
                for j in 0..32usize {
                    for i in 0..16usize {
                        let p = j * 48 + 32 + i;
                        let q = (j + 16) * 48 + i;
                        assert_eq!(a.z[p].to_bits(), b.z[q].to_bits(), "{} lod {lod}", s.name);
                        assert_eq!(a.ground[p], b.ground[q], "{} lod {lod}", s.name);
                        assert_eq!(a.biome[p], b.biome[q]);
                        assert_eq!(a.tone[p], b.tone[q]);
                        assert_eq!(a.shore_m[p].to_bits(), b.shore_m[q].to_bits());
                        assert_eq!(a.canopy[p].to_bits(), b.canopy[q].to_bits());
                    }
                }
            }
        }
    }

    #[test]
    fn adaptive_matches_full_evaluation() {
        for world in worlds() {
            let (mut err, mut wrong, mut n) = (vec![], 0, 0);
            for (i, s) in world.settlements.iter().enumerate() {
                let lod = (1 + i % 12) as u8;
                let t = texel_m(lod);
                // Beside the settlement, where terrain is natural.
                let p = s.pos + DVec2::splat(s.kind.radius_m() as f64 * 1.5 + 40.0 * t);
                for p in [p, s.pos] {
                    let x = (p.x / t) as i64 / 4 * 4;
                    let y = (p.y / t) as i64 / 4 * 4;
                    let a = sample_surface(&world, lod, (x, y), (16, 16), &|| false).unwrap();
                    for (i, (z, rgb)) in full(&world, lod, x, y, 64).into_iter().enumerate() {
                        err.push((a.z[i] - z).abs() / t as f32);
                        wrong += (a.tone[i].rgb - rgb).abs().max_element().gt(&0.03) as usize;
                        n += 1;
                    }
                }
            }
            err.sort_by(f32::total_cmp);
            let p99 = err[n * 99 / 100];
            println!(
                "p99 height error {p99:.3} texels, wrong colour {:.2}%",
                100.0 * wrong as f64 / n as f64
            );
            assert!(p99 < 0.25, "p99 height error {p99} texels");
            assert!(
                wrong * 50 < n,
                "{wrong} of {n} texels have the wrong colour"
            );
        }
    }

    #[test]
    fn cancellation_stops_sampling() {
        let world = &worlds()[0];
        assert!(sample_surface(world, 9, (400, 400), (4, 4), &|| true).is_none());
    }
}
