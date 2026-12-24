//! Runtime sampling: smooth parent surface plus band-limited detail that follows its slopes,
//! rivers, storm exposure and chasms. Pure function of position and sample spacing.

use glam::DVec2;
use rayon::prelude::*;
use roshar_lore::terrain::ShatteredPlainsControl;

use super::chasms::ChasmField;
use super::grid::{coast_distance_km, storm_energy, upwind_shelter};
use super::solve::{RIVER_AREA_KM2, soft_disc};
use super::{BaseMap, SEED, Surface};
use crate::hydrology::PURELAKE_WATER_Z;
use crate::noise::{cell_of, smoothstep, splitmix64};

/// Terrain at a point.
#[derive(Clone, Copy, Debug, Default)]
pub struct BaseSample {
    /// Ground, or the bed under water.
    pub height: f32,
    /// Surface level of the sea or lake here, or NaN on land.
    pub water: f32,
    /// Approximate signed distance to the shore, metres, positive on land.
    pub shore_m: f32,
    /// Highstorm strength arriving here, `0..1`, after shelter from higher ground upwind.
    pub storm: f32,
    /// `-1` fully storm-facing (east) .. `1` lee slope.
    pub lee: f32,
    /// `0..1` calm, crem-filled hollow behind higher ground.
    pub lait: f32,
    /// `0..1` local ruggedness (alpine relief).
    pub alpine: f32,
    /// River water level, or NaN away from rivers; `river_m` is distance to its centre line.
    pub river_level: f32,
    pub river_m: f32,
    pub river_width: f32,
    /// Fall along the river, m/m.
    pub river_fall: f32,
    /// Steepness (m/m) of the ground down to the gullies, without chasm walls.
    pub slope: f32,
    /// `0..1` chasm floor in the Shattered Plains.
    pub chasm: f32,
}

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: [f32; 4], // x, y (metres), level, width
    b: [f32; 4],
    /// Fall along the river at both ends, m/m; shared with the neighbouring segments.
    fall: [f32; 2],
    /// Metres of river left from `b` to the chasm it falls into; infinite if it reaches water.
    rest: f32,
    /// The river this is a part of, and its metres left from `b` to the end, where it joins another.
    line: u32,
    left: f32,
    /// Height of the waterfall on this reach, zero for none, and metres from `a` to its lip.
    drop: f32,
    lip: f32,
}

impl Seg {
    fn len(&self) -> f32 {
        (self.b[0] - self.a[0]).hypot(self.b[1] - self.a[1])
    }
}

/// Where a river falls: over a knickpoint of its own, or into a chasm of the Shattered Plains.
#[derive(Clone, Copy, Debug)]
pub struct RiverFall {
    /// Middle of the lip.
    pub pos: DVec2,
    /// Unit vector downstream.
    pub on: DVec2,
    /// Water level above the fall.
    pub level: f32,
    pub width: f32,
    /// Height of the fall; zero at a chasm, whose own depth decides it.
    pub drop: f32,
}

/// Least fall of a river reach (one node spacing) that is gathered into a waterfall, metres.
const STEEP_REACH_M: f32 = 60.0;
/// Least distance between two waterfalls, metres.
const FALL_SPACING_M: f32 = 25_000.0;

/// River centre line in world space, headwater first.
#[derive(Clone, Debug)]
pub struct RiverLine {
    pub points: Vec<DVec2>,
    pub levels: Vec<f32>,
    pub widths: Vec<f32>,
    pub drawn: bool,
    /// Map nodes along the line, headwater first.
    pub nodes: Vec<u32>,
    /// Falls into a chasm of the Shattered Plains just past its last node.
    pub swallowed: bool,
}

/// Depth of the shallowest chasm that swallows a river, metres.
const SWALLOW_M: f32 = 24.0;

/// A stretch of a river stem that carries water, in warped space.
#[derive(Clone, Debug)]
struct Line {
    /// Position, level and width of each vertex.
    v: Vec<[f32; 4]>,
    nodes: Vec<u32>,
    drawn: bool,
    swallowed: bool,
}

/// Decoded base map plus the fields derived from it at load.
pub struct TerrainBase {
    pub map: BaseMap,
    /// Spline coefficients of the ground, water counting as zero.
    coef: Vec<f32>,
    /// Smoothed neighbourhood minimum and range, storm strength, upwind shelter.
    fields: Vec<[f32; 4]>,
    /// Shore distance (km, fine but clamped), the same unclamped, nearest water level,
    /// smoothed distance offshore (km).
    coast: Vec<[f32; 4]>,
    segs: Vec<Seg>,
    /// CSR index of segments per grid cell.
    seg_start: Vec<u32>,
    seg_ids: Vec<u32>,
    lines: Vec<Line>,
    /// Plunge pools of the rivers that fall into chasms: centre, radius, water level and
    /// foot of the fall.
    pools: Vec<(DVec2, f32, f32, DVec2)>,
    pub chasms: ChasmField,
    /// Centre and radius (km) of authored flats, which stay nearly level.
    plains: Vec<(DVec2, f64)>,
    /// Lattice orientation per gully octave.
    turns: [DVec2; 6],
}

/// Lattice hash with a single avalanche round, half the cost of `noise::hash2`.
#[inline(always)]
fn hash_cell(seed: u64, x: i64, y: i64) -> u64 {
    let k = (x as u64).wrapping_mul(0x9E37_79B1_85EB_CA87)
        ^ (y as u64)
            .wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            .rotate_left(31);
    splitmix64(k ^ seed.wrapping_mul(0xD6E8_FEB8_6659_FD93))
}

// A worker usually walks many adjacent points of the same noise cell.
// Keep one cell per octave, validating the full seed and lattice coordinates
// on every lookup. Sharing a slot only costs a miss.
type Gradients = [[f32; 4]; 4];
type Pivots = [[(f32, f32); 3]; 3];
type Cells<T, const N: usize> = [std::cell::Cell<Option<NoiseCell<T>>>; N];

#[derive(Clone, Copy)]
struct NoiseCell<T> {
    key: (u64, i64, i64),
    values: T,
}

thread_local! {
    static CORNERS: Cells<Gradients, 128> = const { [const { std::cell::Cell::new(None) }; 128] };
    static PIVOTS: Cells<Pivots, 8> = const { [const { std::cell::Cell::new(None) }; 8] };
}

#[inline(always)]
fn lattice<T: Copy, const N: usize>(
    cells: &Cells<T, N>,
    seed: u64,
    x: i64,
    y: i64,
    build: impl FnOnce(u64, i64, i64) -> T,
) -> T {
    let slot = &cells[seed as usize % N];
    let key = (seed, x, y);
    if let Some(cell) = slot.get()
        && cell.key == key
    {
        return cell.values;
    }
    let values = build(seed, x, y);
    slot.set(Some(NoiseCell { key, values }));
    values
}

#[cold]
fn make_gradients(seed: u64, x: i64, y: i64) -> Gradients {
    let gradient = |i, j| {
        let h = hash_cell(seed, i, j);
        [0, 16, 32, 48].map(|shift| ((h >> shift) & 0xffffu64) as f32 / 32_768.0 - 1.0)
    };
    [
        gradient(x, y),
        gradient(x + 1, y),
        gradient(x, y + 1),
        gradient(x + 1, y + 1),
    ]
}

#[inline(always)]
fn gradients(seed: u64, x: i64, y: i64) -> Gradients {
    CORNERS.with(|cells| lattice(cells, seed, x, y, make_gradients))
}

/// Gradient noise and its derivative per unit of `p`.
#[inline(always)]
fn noised(seed: u64, p: DVec2) -> (f32, f32, f32) {
    let (ix, iy, fx, fy) = cell_of(p);
    let [a, b, c, d] = gradients(seed, ix, iy);
    let q = |t: f32| {
        (
            t * t * t * (t * (t * 6.0 - 15.0) + 10.0),
            30.0 * t * t * (t * (t - 2.0) + 1.0),
        )
    };
    let ((u, du), (v, dv)) = (q(fx), q(fy));
    let va = a[0] * fx + a[1] * fy;
    let vb = b[0] * (fx - 1.0) + b[1] * fy;
    let vc = c[0] * fx + c[1] * (fy - 1.0);
    let vd = d[0] * (fx - 1.0) + d[1] * (fy - 1.0);
    let k = va - vb - vc + vd;
    let grad =
        |a: f32, b: f32, c: f32, d: f32| a + u * (b - a) + v * (c - a) + u * v * (a - b - c + d);
    (
        va + u * (vb - va) + v * (vc - va) + u * v * k,
        grad(a[0], b[0], c[0], d[0]) + du * (vb - va + v * k),
        grad(a[1], b[1], c[1], d[1]) + dv * (vc - va + u * k),
    )
}

/// Two independent gradient-noise values from one set of lattice hashes.
#[inline(always)]
pub(super) fn noise_pair(seed: u64, p: DVec2) -> (f32, f32) {
    let (ix, iy, fx, fy) = cell_of(p);
    let q = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (q(fx), q(fy));
    let [a, b, c, d] = gradients(seed, ix, iy);
    let channel = |k: usize| {
        let dx = fx - 1.0;
        let dy = fy - 1.0;
        (a[k] * fx + a[k + 1] * fy) * ((1.0 - u) * (1.0 - v))
            + (b[k] * dx + b[k + 1] * fy) * (u * (1.0 - v))
            + (c[k] * fx + c[k + 1] * dy) * ((1.0 - u) * v)
            + (d[k] * dx + d[k + 1] * dy) * (u * v)
    };
    (channel(0), channel(2))
}

/// `(sin, cos)` of `t` turns, good to about 0.1 %.
fn sin_cos_turns(t: f32) -> (f32, f32) {
    let s = |t: f32| {
        let x = t - ((t + 1_024.5) as i32 - 1_024) as f32;
        let y = 16.0 * x * (0.5 - x.abs());
        y * (0.775 + 0.225 * y.abs())
    };
    (s(t), s(t + 0.25))
}

// Widen before squaring for the precision of hypot without a libm call in every
// octave. All inputs are finite f32, so both squares fit comfortably in f64.
#[inline]
fn length(x: f32, y: f32) -> f32 {
    let (x, y) = (x as f64, y as f64);
    (x * x + y * y).sqrt() as f32
}

/// Stripes per kernel. Below one, neighbouring kernels nearly agree in phase.
const GULLY_TURNS: f32 = 0.68;

// The six gully octaves reuse the jitter of a 3 × 3 neighbourhood.
// Keep the offsets separate so the subtraction order stays identical.
#[cold]
fn make_pivots(seed: u64, x: i64, y: i64) -> Pivots {
    [-1, 0, 1].map(|oy| {
        [-1, 0, 1].map(|ox| {
            let h = hash_cell(seed, x + ox, y + oy);
            let j = |v: u64| 0.15 + (v & 0xffff) as f32 * (0.70 / 65_536.0);
            (j(h), j(h >> 16))
        })
    })
}

/// Stripes running down the slope, `-1..1`, one per unit of `p`, with derivative. `dir` is the across-slope unit
/// vector; `sharp` `0..1` turns rounded spurs into knife ridges between smooth hollows.
///
/// `dir` must keep unit length: shrinking it where the ground levels out would stretch the phase
/// and draw rings around every summit and hollow. Callers fade the amplitude there instead.
fn gully(seed: u64, p: DVec2, across: (f32, f32), sharp: f32, turn: DVec2) -> (f32, f32, f32) {
    // Each octave uses its own lattice orientation so none of them lines up.
    let (ix, iy, fx, fy) = cell_of(turn.rotate(p) / GULLY_TURNS as f64);
    let (tx, ty) = (turn.x as f32, turn.y as f32);
    let dir = (across.0 * tx - across.1 * ty, across.0 * ty + across.1 * tx);
    let (mut s, mut c, mut wt) = (0.0f32, 0.0f32, 1e-6f32);
    let pivots = PIVOTS.with(|cells| lattice(cells, seed, ix, iy, make_pivots));
    for (oy, row) in [-1.0, 0.0, 1.0].into_iter().zip(pivots) {
        for (ox, (jx, jy)) in [-1.0, 0.0, 1.0].into_iter().zip(row) {
            let (px, py) = (fx - ox - jx, fy - oy - jy);
            let w = 1.0 - (px * px + py * py);
            if w > 0.0 {
                let w = w * w * w;
                let (sn, cs) = sin_cos_turns((px * dir.0 + py * dir.1) * GULLY_TURNS);
                s += sn * w;
                c += cs * w;
                wt += w;
            }
        }
    }
    // Mostly normalised, or stripes parallel to the lattice add in phase and show it; but where
    // neighbouring kernels disagree the stripes fade instead of zigzagging at full strength.
    let inv = 1.0 / (length(s, c) + 0.32 * wt);
    let (cs, d) = (c * inv, -s * inv * std::f32::consts::TAU);
    let root = ((1.0 - cs).max(0.0) * 0.5 + 0.012).sqrt();
    let v = cs + (1.25 - 2.0 * root - cs) * sharp;
    let dv = d * (1.0 - sharp + sharp * 0.5 / root);
    (v, dv * across.0, dv * across.1)
}

/// Low ridges leaned east by the wind: steep scarps facing the storms, long ramps behind them.
/// `p` is in wavelengths; roughly `-0.7..0.7`.
pub(super) fn leaned_ridge(seed: u64, p: DVec2) -> f32 {
    let q = DVec2::new(p.x, p.y / 1.5);
    let at = |lean: f32| noise_pair(seed, q - DVec2::new(lean as f64, 0.0)).0;
    // Shifting the lookup by the height itself tilts the wave. The shift stays below the inverse
    // of the steepest noise slope: beyond that the surface folds over and leaves thin loops.
    at(LEAN * at(LEAN * at(0.0)))
}

/// Furthest a valley side reaches from its river, on top of three river widths.
const VALLEY_REACH_M: f32 = 3_000.0;
const LEAN: f32 = 0.5;
const PURELAKE_DEPTH: f32 = 1.6;
/// How far small gullies turn toward the walls of larger ones. At 1 they meet at right angles,
/// which hatches the slope, and swing round abruptly along every crest and hollow.
const FOLLOW: f32 = 0.55;

/// Nearest river as seen from a point.
#[derive(Clone, Copy, Default)]
struct Reach {
    d: f32,
    level: f32,
    width: f32,
    /// Fall along the river, m/m.
    fall: f32,
    /// Half width of the level valley floor.
    floor: f32,
    /// Unit vector away from the river.
    away: (f32, f32),
    /// Beyond the chasm the river falls into: no water here.
    past: bool,
    /// Metres of river left to that chasm.
    rest: f32,
    /// Which river, and its metres left to the end of the line.
    line: u32,
    left: f32,
    /// How far the gorge below a waterfall lies under `level`, and metres downstream of the lip.
    drop: f32,
    since: f32,
}

/// The surroundings that shape the valleys at a point.
struct ValleySite {
    /// Ground before rivers cut it.
    h: f32,
    /// Grade of the valley sides.
    side: f32,
    /// Local variation of the floor width and side grade.
    vary: f32,
    mouth: f32,
    /// Metres over which valley sides round into the ground above.
    round: f32,
    cell: f32,
}

impl ValleySite {
    /// Fades valleys out with distance and where the spacing is too coarse to show them.
    fn weight(&self, r: &Reach) -> f32 {
        let reach = VALLEY_REACH_M + 3.0 * r.width;
        self.seen(r) * (1.0 - smoothstep(0.55 * reach, reach, r.d))
    }

    fn seen(&self, r: &Reach) -> f32 {
        smoothstep(self.cell * 1.25, self.cell * 2.4, 2.0 * r.floor + 900.0)
    }

    fn cut(&self, r: &Reach, w: f32) -> Cut {
        let out = (r.d - r.floor).max(0.0);
        // Concave foot, then an even side slope.
        let grade = self.side * self.vary.clamp(0.6, 1.5) * out / (out + 120.0);
        let v = r.level + 1.5 + 0.004 * r.d + grade * out;
        // Smooth minimum with the surrounding ground.
        let t = (0.5 + 0.5 * (self.h - v) / self.round).clamp(0.0, 1.0);
        Cut {
            depth: ((self.h - v) * t + self.round * t * (1.0 - t) * 0.5) * w,
            // Slower than the height itself, so that gullies turn into the valley gradually.
            k: smoothstep(-self.round, 12.0 * self.round, self.h - v) * w,
            grade,
            away: r.away,
            out,
        }
    }
}

/// How far a valley lowers the ground.
#[derive(Clone, Copy, Default)]
struct Cut {
    depth: f32,
    /// Weight of the valley side in the resulting slope, its grade and direction.
    k: f32,
    grade: f32,
    away: (f32, f32),
    /// Distance outside the valley floor.
    out: f32,
}

/// All valleys that reach a point. Every member changes smoothly where one river takes over from
/// another; a jump in slope alone would become a scarp once gullies follow it.
struct Valleys {
    /// The channel with the smallest signed distance to its bank.
    main: Reach,
    /// Deepest cut; slope and distance are means weighted by depth.
    cut: Cut,
    /// `0..1` outside valley floors.
    open: f32,
    /// Rivers whose floors are close: reach, weight near the bank, weight on the floor.
    floors: [(Reach, f32, f32); 8],
    count: usize,
}

impl Valleys {
    /// Blend the water surface where the nearest bank changes. Keep the
    /// signed distance to the union: averaging centreline distances alone
    /// would narrow the channel at a junction.
    fn channel(&self) -> Reach {
        let mut r = self.main;
        let mut edge = r.d - 0.5 * r.width;
        if self.count < 2 {
            return r;
        }
        // Water rounds off the corners where two rivers meet.
        let mut worn = 0.0f32;
        for (s, _, _) in &self.floors[..self.count] {
            if s.line == r.line {
                continue;
            }
            // Only on the side the smaller river comes from, not on the bank across.
            let (side, stem) = if s.left < r.left { (s, &r) } else { (&r, s) };
            let k =
                1.1 * side.width.min(stem.width) * smoothstep(0.0, 0.35 * stem.width, side.left);
            let apart = s.d - 0.5 * s.width - edge;
            if apart < k {
                worn = worn.max((k - apart).powi(2) / (4.0 * k));
            }
        }
        edge -= worn;
        let (mut sum, mut level, mut fall, mut width) = (0.0, 0.0, 0.0, 0.0);
        for (s, _, _) in &self.floors[..self.count] {
            let delta = s.d - 0.5 * s.width - worn - edge;
            let w = 1.0 - smoothstep(0.0, 48.0, delta);
            level += s.level * w;
            fall += s.fall * w;
            width += s.width * w;
            sum += w;
        }
        if sum > 1.0 {
            r.level = level / sum;
            r.fall = fall / sum;
            r.width = width / sum;
        }
        r.width = r.width.max(-2.0 * edge);
        r.d = edge + 0.5 * r.width;
        r
    }

    /// Raise ground that lies below the water line next to a river.
    fn bank(&self, h: f32) -> f32 {
        let lift = |(r, near, _): &(Reach, f32, f32)| (r.level + 1.5 - h) * near;
        h + self.floors[..self.count]
            .iter()
            .map(lift)
            .fold(0.0, f32::max)
    }

    /// Hold valley floors a little above the water.
    fn level_floors(&self, h: f32) -> f32 {
        let (mut down, mut up) = (0.0f32, 0.0f32);
        for (r, _, k) in &self.floors[..self.count] {
            down = down.min((r.level + 6.0 - h) * k);
            up = up.max((r.level + 0.5 - h) * k);
        }
        h + down + up
    }
}

fn river_width(area_km2: f32) -> f32 {
    (2.6 * area_km2.powf(0.42)).clamp(20.0, 900.0)
}

/// Surface level of the closest water at every node; sea level away from inland water.
fn water_levels(map: &BaseMap) -> Vec<f32> {
    let g = &map.grid;
    let own = |i: usize| match map.surface[i] {
        Surface::Land => f32::NAN,
        Surface::Sea => 0.0,
        Surface::Purelake => PURELAKE_WATER_Z,
        Surface::Lake => map.z[i],
    };
    let mut v: Vec<f32> = (0..g.len()).map(own).collect();
    for _ in 0..4 {
        let s = v.clone();
        for i in (g.w..g.len() - g.w).filter(|i| s[*i].is_nan()) {
            for j in [i - 1, i + 1, i - g.w, i + g.w] {
                if !s[j].is_nan() {
                    v[i] = s[j];
                }
            }
        }
    }
    v.iter()
        .map(|v| if v.is_nan() { 0.0 } else { *v })
        .collect()
}

/// Coefficients that make the B-spline follow the nodes of hill country closely; a plain B-spline
/// takes half the depth out of valleys two nodes wide. High ranges keep the smoother surface.
fn spline_coefficients(map: &BaseMap, range: &[f32]) -> Vec<f32> {
    let g = &map.grid;
    let z: Vec<f32> = map.z.iter().map(|v| v.max(0.0)).collect();
    let mut c = z.clone();
    for _ in 0..2 {
        let s = c.clone();
        c.par_iter_mut().enumerate().for_each(|(i, v)| {
            let (x, y) = (i % g.w, i / g.w);
            if x == 0 || y == 0 || x + 1 == g.w || y + 1 == g.h || map.shore[i] < 4.0 {
                return;
            }
            let row = |j: usize| s[j - 1] + 4.0 * s[j] + s[j + 1];
            let at = (row(i - g.w) + 4.0 * row(i) + row(i + g.w)) / 36.0;
            let k = 1.0 - smoothstep(450.0, 1_100.0, range[i]);
            *v = (*v + (z[i] - at) * k).max(0.4 * z[i]);
        });
    }
    c
}

// A close-up tile resolves almost every octave. Only the transition
// band needs a division and cubic interpolation.
#[inline(always)]
fn relief_weight(cell: f32, wl: f32) -> f32 {
    if wl >= cell * 2.4 {
        1.0
    } else {
        smoothstep(cell * 1.25, cell * 2.4, wl)
    }
}

/// Sea floor depth at `d` kilometres offshore: a shallow shelf, then an even fall to the deep.
fn sea_depth(d: f32) -> f32 {
    (0.6 + 5.0 * d + 0.22 * d * d).min(4_000.0)
}

impl TerrainBase {
    /// `plains` are the centres and radii (km) of authored flats.
    pub fn new(
        map: BaseMap,
        plains: Vec<(DVec2, f64)>,
        shattered: &ShatteredPlainsControl,
    ) -> Self {
        let g = map.grid;
        let r = ((2_560.0 / g.dx).round() as i32).max(1);
        let (lo, range): (Vec<f32>, Vec<f32>) = (0..g.len())
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % g.w) as i32, (i / g.w) as i32);
                let (mut lo, mut hi) = (f32::MAX, f32::MIN);
                for j in (y - r).max(0)..=(y + r).min(g.h as i32 - 1) {
                    for k in (x - r).max(0)..=(x + r).min(g.w as i32 - 1) {
                        let v = map.z[j as usize * g.w + k as usize].max(0.0);
                        (lo, hi) = (lo.min(v), hi.max(v));
                    }
                }
                (lo, hi - lo)
            })
            .unzip();
        let none = vec![0u8; g.len()];
        let sink: Vec<u8> = map
            .surface
            .iter()
            .map(|s| (*s != Surface::Land) as u8)
            .collect();
        let lo = g.blur(&lo, &none, 2_560.0);
        let range = g.blur(&range, &none, 2_560.0);
        let storm = storm_energy(&g, &map.z, &sink);
        let shelter = g.blur(&upwind_shelter(&g, &map.z), &none, 2_560.0);
        let dry: Vec<u8> = sink.iter().map(|s| 1 - s).collect();
        let (to_water, to_land) = rayon::join(
            || coast_distance_km(&g, &sink),
            || coast_distance_km(&g, &dry),
        );
        let offshore = g.blur(&to_land, &none, 14_000.0);
        let level = water_levels(&map);
        let coef = spline_coefficients(&map, &range);
        let mut t = Self {
            coast: (0..g.len())
                .map(|i| {
                    [
                        map.shore[i],
                        to_water[i] - to_land[i],
                        level[i],
                        offshore[i],
                    ]
                })
                .collect(),
            fields: (0..g.len())
                .map(|i| [lo[i], range[i], storm[i], shelter[i]])
                .collect(),
            segs: Vec::new(),
            seg_start: vec![0; g.len() + 1],
            seg_ids: Vec::new(),
            lines: Vec::new(),
            pools: Vec::new(),
            chasms: ChasmField::new(shattered),
            plains,
            turns: std::array::from_fn(|k| DVec2::from_angle(0.45 + k as f64 * 0.97)),
            coef,
            map,
        };
        t.build_rivers();
        t
    }

    /// Coarse cells that can miss a narrow inlet or island in the trace.
    /// The trace saturates at 5.6 km, so compare only unsaturated values.
    pub(crate) fn uncertain_shores(&self) -> impl Iterator<Item = DVec2> + '_ {
        self.coast
            .iter()
            .enumerate()
            .filter(|(_, c)| c[0].abs() < 5.5 && (c[0] - c[1]).abs() > 4.0)
            .map(|(i, _)| self.unwarp(self.map.grid.pos(i)))
    }

    /// Highest river level allowed at a node this close to open water.
    fn near_shore(&self, n: usize) -> f32 {
        let [shore, _, level, _] = self.coast[n];
        if shore < 5.0 {
            level + 0.3 + 1.2 * shore.max(0.0)
        } else {
            f32::INFINITY
        }
    }

    /// Signed distance to the shore in kilometres at warped position `q`, `base` being the traced
    /// distance there, with the bays, headlands and skerries the map is too coarse to show.
    fn shoreline(&self, p: DVec2, base: f32, cell: f32) -> f32 {
        if base.abs() > 3.8 {
            return base;
        }
        // Some coasts are ragged, others run smooth for tens of kilometres.
        let ragged = 0.75 + 0.95 * smoothstep(-0.30, 0.35, noise_pair(SEED ^ 60, p / 70_000.0).0);
        let near = 1.0 - smoothstep(2.6, 3.8, base.abs());
        let mut c = base;
        for (k, (wl, amp)) in [
            (6_400.0f32, 3.60f32),
            (2_900.0, 2.30),
            (1_250.0, 1.10),
            (540.0, 0.48),
            (230.0, 0.19),
            (95.0, 0.070),
        ]
        .into_iter()
        .enumerate()
        {
            let close = 1.0 - smoothstep(amp + 0.2, amp * 2.0 + 0.4, c.abs());
            let w = near * close * smoothstep(cell * 1.25, cell * 2.4, wl);
            if w <= 0.001 {
                break;
            }
            // Folding one component sharpens headlands and leaves rocks standing offshore.
            let (a, b) = noise_pair(SEED ^ (61 + k as u64), p / wl as f64);
            c += (a + 0.55 * (0.22 - b.abs())) * amp * ragged * w;
        }
        c
    }

    /// Smooth river lines, give them levels that never rise downstream, and index them by cell.
    fn build_rivers(&mut self) {
        let g = self.map.grid;
        let mut pos: Vec<Option<(DVec2, f32)>> = vec![None; g.len()];
        // Lowest parent ground met on the way down, across confluences: tributaries first.
        let mut low = vec![f32::INFINITY; g.len()];
        for r in self.map.rivers.iter().rev() {
            let mut run = f32::INFINITY;
            for &n in &r.nodes {
                let n = n as usize;
                let ground = match self.map.surface[n] {
                    // Rivers reach the shore at the level of the water they join.
                    Surface::Land => self
                        .parent(g.pos(n))
                        .0
                        .min(self.map.z[n] + 25.0)
                        .min(self.near_shore(n)),
                    _ => self.coast[n][2],
                };
                run = run.min(ground).min(low[n]);
                if self.coast[n][2] == PURELAKE_WATER_Z {
                    run = run.max(PURELAKE_WATER_Z);
                }
                low[n] = run;
            }
        }
        let mut stems: Vec<Vec<[f32; 4]>> = Vec::with_capacity(self.map.rivers.len());
        for r in &self.map.rivers {
            let mut p: Vec<DVec2> = r.nodes.iter().map(|n| g.pos(*n as usize)).collect();
            let last = p.len() - 1;
            if let Some((q, _)) = pos[r.nodes[last] as usize] {
                p[last] = q;
            }
            for _ in 0..3 {
                let s = p.clone();
                for k in 1..last {
                    p[k] = (s[k - 1] + s[k] * 2.0 + s[k + 1]) * 0.25;
                }
            }
            let mut line: Vec<[f32; 4]> = Vec::with_capacity(p.len());
            let mut lvl = f32::INFINITY;
            // Never below the water or the stem the river runs into.
            let mouth = r.nodes[last] as usize;
            let end = pos[mouth].map_or(self.coast[mouth][2], |p| p.1);
            for (k, n) in r.nodes.iter().enumerate() {
                let n = *n as usize;
                lvl = lvl.min(low[n]).max(end);
                line.push([
                    p[k].x as f32,
                    p[k].y as f32,
                    lvl,
                    river_width(r.area_km2[k]),
                ]);
                pos[n].get_or_insert((p[k], lvl));
            }
            stems.push(line);
        }
        self.lines = self.wet_lines(&stems);
        for (id, l) in self.lines.iter().enumerate() {
            let (line, swallowed) = (&l.v, l.swallowed);
            let falls: Vec<f32> = line
                .windows(2)
                .map(|w| {
                    (w[0][2] - w[1][2]) / (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]).max(1.0)
                })
                .collect();
            let mut left = vec![0.0; line.len()];
            for k in (1..line.len()).rev() {
                let (a, b) = (line[k - 1], line[k]);
                left[k - 1] = left[k] + (b[0] - a[0]).hypot(b[1] - a[1]);
            }
            let at = |k: usize| {
                let near = &falls[k.saturating_sub(1)..(k + 1).min(falls.len())];
                near.iter().sum::<f32>() / near.len() as f32
            };
            self.segs
                .extend(line.windows(2).enumerate().map(|(k, w)| Seg {
                    a: w[0],
                    b: w[1],
                    fall: [at(k), at(k + 1)],
                    rest: if swallowed {
                        left[k + 1]
                    } else {
                        f32::INFINITY
                    },
                    line: id as u32,
                    left: left[k + 1],
                    drop: 0.0,
                    lip: 0.0,
                }));
        }
        self.place_falls();
        let mut cells: Vec<(u32, u32)> = Vec::new();
        for (id, s) in self.segs.iter().enumerate() {
            let pad = (VALLEY_REACH_M + s.a[3].max(s.b[3]) * 3.0) / g.dx as f32;
            let d = g.dx as f32;
            let span = |a: f32, b: f32, n: usize| {
                let lo = (a.min(b) / d - pad).floor().max(0.0) as usize;
                (lo, ((a.max(b) / d + pad) as usize).min(n - 1))
            };
            let ((x0, x1), (y0, y1)) = (span(s.a[0], s.b[0], g.w), span(s.a[1], s.b[1], g.h));
            for y in y0..=y1 {
                cells.extend((x0..=x1).map(|x| ((y * g.w + x) as u32, id as u32)));
            }
        }
        cells.par_sort_unstable();
        for (c, _) in &cells {
            self.seg_start[*c as usize + 1] += 1;
        }
        for i in 0..g.len() {
            self.seg_start[i + 1] += self.seg_start[i];
        }
        self.seg_ids = cells.into_iter().map(|c| c.1).collect();
        self.pools = (self.river_falls().iter())
            .filter(|f| f.drop == 0.0)
            .filter_map(|f| {
                // The floor between the walls, which can stand closer than the river is wide.
                let floor: Vec<f32> = (1..)
                    .map(|k| 6.0 * k as f32)
                    .take_while(|m| *m < f.width)
                    .map(|m| self.sample(f.pos + f.on * m as f64, 2.0).height)
                    .skip_while(|h| *h > f.level - 15.0)
                    .take_while(|h| *h < f.level - 15.0)
                    .collect();
                let level = floor.iter().copied().reduce(f32::min)? - 0.6;
                let centre = f.pos + f.on * (3.0 * floor.len() as f64).min(0.3 * f.width as f64);
                Some((centre, 0.7 * f.width, level, f.pos + f.on * 9.0))
            })
            .collect();
    }

    /// Gather most of the descent of the steepest reaches into one waterfall each. The river has
    /// cut a gorge back from the foot, which runs out where the reach ends, so nothing outside the
    /// reach changes.
    fn place_falls(&mut self) {
        let mid = |s: &Seg| ((s.a[0] + s.b[0]) * 0.5, (s.a[1] + s.b[1]) * 0.5);
        let joined = |s: &Seg, t: &Seg| s.a == t.a || s.a[..2] == t.b[..2] || s.b[..2] == t.a[..2];
        let mut steep: Vec<usize> = (0..self.segs.len())
            .filter(|i| {
                let s = &self.segs[*i];
                s.a[2] - s.b[2] >= STEEP_REACH_M && s.a[3] <= 160.0 && s.len() >= 1_500.0
            })
            .collect();
        steep.sort_by(|i, j| {
            let fall = |k: usize| self.segs[k].a[2] - self.segs[k].b[2];
            fall(*j).total_cmp(&fall(*i)).then(i.cmp(j))
        });
        let mut placed: Vec<(f32, f32)> = Vec::new();
        for i in steep {
            let s = self.segs[i];
            let (x, y) = mid(&s);
            if (placed.iter()).any(|(px, py)| (px - x).hypot(py - y) < FALL_SPACING_M) {
                continue;
            }
            let p = self.unwarp(DVec2::new(x as f64, y as f64));
            let flat = |(c, km): &(DVec2, f64)| p.distance(*c) < km * 1.1e3;
            if self.chasms.inside(p) > 0.0 || self.plains.iter().any(flat) {
                continue;
            }
            let (len, lip) = (s.len(), 0.14 * s.len());
            // Another channel close by would run along the edge of the gorge.
            let crowded = self.segs.iter().any(|o| {
                let (ox, oy) = mid(o);
                (ox - x).hypot(oy - y) < 0.5 * (len + o.len()) + 700.0
                    && !joined(&s, o)
                    && (0..=8).any(|k| {
                        let t = (lip + (len - lip) * k as f32 / 8.0) / len;
                        let q = [0, 1].map(|c| s.a[c] + (s.b[c] - s.a[c]) * t);
                        let v = [o.b[0] - o.a[0], o.b[1] - o.a[1]];
                        let w = [q[0] - o.a[0], q[1] - o.a[1]];
                        let u = (w[0] * v[0] + w[1] * v[1]) / (v[0] * v[0] + v[1] * v[1]).max(1.0);
                        let u = u.clamp(0.0, 1.0);
                        (w[0] - v[0] * u).hypot(w[1] - v[1] * u) < 600.0
                    })
            });
            if crowded {
                continue;
            }
            placed.push((x, y));
            let s = &mut self.segs[i];
            s.lip = lip;
            s.drop = (0.75 * (s.a[2] - s.b[2]) * (1.0 - lip / len)).min(110.0);
        }
    }

    /// Every waterfall of the rivers, in world space.
    pub fn river_falls(&self) -> Vec<RiverFall> {
        (self.segs.iter())
            .filter(|s| s.drop > 0.0 || s.rest == 0.0)
            .map(|s| {
                let at = |m: f32| {
                    let t = (m / s.len().max(1.0)) as f64;
                    let q = |c: usize| s.a[c] as f64 + (s.b[c] - s.a[c]) as f64 * t;
                    self.unwarp(DVec2::new(q(0), q(1)))
                };
                let m = if s.drop > 0.0 { s.lip } else { s.len() };
                let t = m / s.len().max(1.0);
                RiverFall {
                    pos: at(m),
                    on: (at(m) - at(m - 20.0)).normalize_or(DVec2::X),
                    level: s.a[2] + (s.b[2] - s.a[2]) * t,
                    width: s.a[3] + (s.b[3] - s.a[3]) * t,
                    drop: s.drop,
                }
            })
            .collect()
    }

    /// The stretches of the river stems that carry water. A river ends at the first chasm it
    /// meets, and what flows on past the Shattered Plains is only what gathers beyond them.
    fn wet_lines(&self, stems: &[Vec<[f32; 4]>]) -> Vec<Line> {
        let rivers = &self.map.rivers;
        let n = self.map.grid.len();
        // Catchment lost to chasms upstream of a node, by way of its tributaries.
        let mut lost_above = vec![0.0f32; n];
        // Nodes that a tributary still reaches.
        let mut joined = vec![false; n];
        let mut out: Vec<Vec<Line>> = vec![Vec::new(); rivers.len()];
        // Tributaries first.
        for (i, r) in rivers.iter().enumerate().rev() {
            let line = &stems[i];
            let last = line.len() - 1;
            let mut lost = 0.0f32;
            let mut run: Option<Line> = None;
            for k in 0..=last {
                let node = r.nodes[k] as usize;
                if k < last {
                    lost += lost_above[node];
                }
                let area = r.area_km2[k] - lost;
                // Nothing upstream is lost on an ordinary river, so all of it is kept.
                let flows = lost == 0.0 || area >= RIVER_AREA_KM2;
                let inside = self
                    .chasms
                    .inside(self.unwarp(DVec2::new(line[k][0] as f64, line[k][1] as f64)));
                if run.is_none() && flows && k < last && (inside <= 0.02 || joined[node]) {
                    run = Some(Line {
                        v: Vec::new(),
                        nodes: Vec::new(),
                        drawn: r.drawn,
                        swallowed: false,
                    });
                }
                let Some(l) = &mut run else {
                    if inside > 0.02 {
                        lost = r.area_km2[k];
                    }
                    continue;
                };
                let mut v = line[k];
                v[3] = river_width(area);
                l.v.push(v);
                l.nodes.push(r.nodes[k]);
                if k < last
                    && let Some(end) = self.first_chasm(v, line[k + 1])
                {
                    l.v.push(end);
                    l.swallowed = true;
                    // A trickle that rises at the very rim is no river.
                    if l.nodes.len() > 2 || l.nodes.iter().any(|n| joined[*n as usize]) {
                        out[i].extend(run.take());
                    }
                    run = None;
                    lost = r.area_km2[k];
                }
            }
            if let Some(l) = run {
                joined[r.nodes[last] as usize] = true;
                out[i].push(l);
            }
            lost_above[r.nodes[last] as usize] += lost;
        }
        out.into_iter().flatten().collect()
    }

    /// Where the river reach from `a` to `b` first drops into a chasm.
    fn first_chasm(&self, a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
        const STEP_M: f32 = 8.0;
        let world = |v: &[f32; 4]| self.unwarp(DVec2::new(v[0] as f64, v[1] as f64));
        if self
            .chasms
            .inside(world(&a))
            .max(self.chasms.inside(world(&b)))
            <= 0.0
        {
            return None;
        }
        let steps = ((b[0] - a[0]).hypot(b[1] - a[1]) / STEP_M).ceil().max(1.0) as usize;
        // Deep for four steps running, so that the far wall is a chasm's and not a notch's.
        let mut open: Option<(usize, [f32; 4])> = None;
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let at: [f32; 4] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
            if self.chasms.sample(world(&at), 1.0).depth_m < SWALLOW_M {
                open = None;
                continue;
            }
            let (from, end) = *open.get_or_insert((k, at));
            if k - from >= 3 {
                return Some([end[0], end[1], end[2], a[3]]);
            }
        }
        None
    }

    /// River lines at their world positions.
    pub fn river_lines(&self) -> Vec<RiverLine> {
        self.lines
            .iter()
            .map(|l| RiverLine {
                points: (l.v.iter())
                    .map(|v| self.unwarp(DVec2::new(v[0] as f64, v[1] as f64)))
                    .collect(),
                levels: l.v.iter().map(|v| v[2]).collect(),
                widths: l.v.iter().map(|v| v[3]).collect(),
                drawn: l.drawn,
                nodes: l.nodes.clone(),
                swallowed: l.swallowed,
            })
            .collect()
    }

    /// The rivers and valleys around `q` (warped space).
    fn river(&self, q: DVec2, site: &ValleySite) -> Option<Valleys> {
        let g = &self.map.grid;
        let c =
            (q.y / g.dx).max(0.0) as usize * g.w + ((q.x / g.dx).max(0.0) as usize).min(g.w - 1);
        let c = c.min(g.len() - 1);
        let mut edge = f32::INFINITY;
        let mut v = Valleys {
            main: Reach::default(),
            cut: Cut::default(),
            open: 1.0,
            floors: [(Reach::default(), 0.0, 0.0); 8],
            count: 0,
        };
        let mut sum = 1e-9f32;
        for id in &self.seg_ids[self.seg_start[c] as usize..self.seg_start[c + 1] as usize] {
            let s = &self.segs[*id as usize];
            let (vx, vy) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
            let (px, py) = ((q.x - s.a[0] as f64) as f32, (q.y - s.a[1] as f64) as f32);
            let along = (px * vx + py * vy) / (vx * vx + vy * vy).max(1.0);
            let t = along.clamp(0.0, 1.0);
            let (ox, oy) = (px - vx * t, py - vy * t);
            let d2 = ox * ox + oy * oy;
            let far = VALLEY_REACH_M + 3.0 * s.a[3].max(s.b[3]);
            if d2 >= far * far {
                continue;
            }
            let d = d2.sqrt();
            let mix = |k: usize| s.a[k] + (s.b[k] - s.a[k]) * t;
            let (level, width) = (mix(2), mix(3));
            let fall = s.fall[0] + (s.fall[1] - s.fall[0]) * t;
            let gentle = 1.0 - smoothstep(0.0012, 0.014, fall);
            let floor = width * 0.5
                + 12.0
                + width * (0.15 + 2.2 * gentle) * site.vary.max(0.25) * site.mouth;
            let reach = Reach {
                d,
                level,
                width,
                fall,
                floor,
                away: (ox / d.max(1.0), oy / d.max(1.0)),
                past: s.rest == 0.0 && along > 1.0,
                rest: s.rest + (1.0 - t) * (vx * vx + vy * vy).sqrt(),
                line: s.line,
                left: s.left + (1.0 - t) * (vx * vx + vy * vy).sqrt(),
                drop: 0.0,
                since: f32::NEG_INFINITY,
            };
            let mut reach = reach;
            if s.drop > 0.0 {
                // The lip is worn back furthest in midstream.
                let len = s.len();
                let off = (px * vy - py * vx) / len / (0.5 * width);
                let bay = 0.22 * width * (1.0 - off * off).max(0.0)
                    + 0.04 * width * (off * 5.1 + s.lip).sin();
                reach.since = t * len - s.lip + bay;
                if reach.since > 0.0 {
                    reach.drop = s.drop * (1.0 - reach.since / (len - s.lip + bay)).max(0.0);
                }
            }
            // Take the union of the channels. Choosing the nearest
            // centreline lets a small tributary cut a square notch in
            // the wider river even where the tributary is dry.
            let bank = d - width * 0.5;
            if bank < edge {
                (edge, v.main) = (bank, reach);
            }
            let w = site.weight(&reach);
            v.open = v
                .open
                .min(1.0 - w * (1.0 - smoothstep(floor * 0.8, floor + 160.0, d)));
            let near = (1.0 - smoothstep(floor, floor + 500.0, d)) * w;
            if near > 0.0 && v.count < v.floors.len() {
                let half = width * 0.5;
                let on = (1.0 - smoothstep(half, floor.max(half + 25.0), d)) * site.seen(&reach);
                v.floors[v.count] = (reach, near, on);
                v.count += 1;
            }
            if level + 1.5 < site.h + site.round {
                let c = site.cut(&reach, w);
                let k = c.depth.max(0.0).powi(3);
                sum += k;
                v.cut.depth = v.cut.depth.max(c.depth);
                v.cut.k += c.k * k;
                v.cut.grade += c.grade * k;
                v.cut.away.0 += c.away.0 * k;
                v.cut.away.1 += c.away.1 * k;
                v.cut.out += c.out * k;
            }
        }
        let c = &mut v.cut;
        for m in [
            &mut c.k,
            &mut c.grade,
            &mut c.away.0,
            &mut c.away.1,
            &mut c.out,
        ] {
            *m /= sum;
        }
        edge.is_finite().then_some(v)
    }

    /// Node-lattice breaking displacement, band-limited to `cell`.
    fn warp(&self, p: DVec2, cell: f32) -> DVec2 {
        let mut d = DVec2::ZERO;
        for (k, wl, amp) in [
            (0u64, 9_000.0f64, 1_300.0f32),
            (1, 3_600.0, 450.0),
            (2, 24_000.0, 3_600.0),
        ] {
            let w = (amp * relief_weight(cell, wl as f32)) as f64;
            if w > 0.01 {
                let n = noise_pair(SEED ^ (50 + k), p / wl);
                d += DVec2::new(n.0 as f64, n.1 as f64) * w;
            }
        }
        d
    }

    /// World position whose warped position is `q`.
    pub fn unwarp(&self, q: DVec2) -> DVec2 {
        let mut p = q;
        for _ in 0..12 {
            p = q - self.warp(p, 0.0);
        }
        p
    }

    /// Uniform cubic B-spline value and gradient (m/m).
    fn parent(&self, p: DVec2) -> (f32, f32, f32) {
        let g = &self.map.grid;
        let gx = (p.x / g.dx).clamp(1.0, g.w as f64 - 3.001);
        let gy = (p.y / g.dx).clamp(1.0, g.h as f64 - 3.001);
        let (x, y) = (gx as usize, gy as usize);
        let basis = |t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            let w = [
                (1.0 - 3.0 * t + 3.0 * t2 - t3) / 6.0,
                (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
                (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
                t3 / 6.0,
            ];
            let d = [
                -0.5 * (1.0 - t) * (1.0 - t),
                1.5 * t2 - 2.0 * t,
                -1.5 * t2 + t + 0.5,
                0.5 * t2,
            ];
            (w, d)
        };
        let (wx, dx) = basis((gx - x as f64) as f32);
        let (wy, dy) = basis((gy - y as f64) as f32);
        let (mut v, mut vx, mut vy) = (0.0, 0.0, 0.0);
        for j in 0..4 {
            let row = &self.coef[(y + j - 1) * g.w + x - 1..][..4];
            let (mut r, mut rx) = (0.0, 0.0);
            for i in 0..4 {
                let z = row[i];
                r += z * wx[i];
                rx += z * dx[i];
            }
            v += r * wy[j];
            vx += rx * wy[j];
            vy += r * dy[j];
        }
        let k = 1.0 / g.dx as f32;
        (v, vx * k, vy * k)
    }

    /// Surface of the water closest to `p`, zero away from lakes.
    pub fn water_level(&self, p: DVec2) -> f32 {
        self.coast[self.map.grid.node(p)][2]
    }

    pub fn height(&self, p: DVec2, cell: f32) -> f32 {
        self.sample(p, cell).height
    }

    /// Terrain at `p` containing only features resolvable at vertex spacing `cell`.
    pub fn sample(&self, p: DVec2, cell: f32) -> BaseSample {
        let g = &self.map.grid;
        let nw = |wl: f32| relief_weight(cell, wl);
        let q = p + self.warp(p, cell);
        let [near, far, level, offshore] = g.bilinear4(&self.coast, q);
        // The coarse distance transform can miss a whole inlet. Preserve
        // the traced coast there, and blend into the long-range distance
        // only as the trace saturates beyond the last coastal detail.
        let shore = if near.abs() <= 3.8 {
            self.shoreline(p, near, cell)
        } else {
            let t = smoothstep(3.8, 5.6, near.abs()) * smoothstep(5.6, 9.0, far.abs());
            near + (far - near) * t
        };
        if shore <= 0.0 {
            // Take the level from the nearest node: lakes and sea do not blend.
            let level = self.coast[g.node(q)][2];
            let rough = 1.0 + 0.7 * noise_pair(SEED ^ 70, p / 55_000.0).0;
            let mut depth =
                sea_depth(-shore + (offshore + shore) * smoothstep(3.0, 16.0, -shore)) * rough;
            if level == PURELAKE_WATER_Z {
                depth = depth.min(PURELAKE_DEPTH);
            } else if level > 0.0 {
                depth = depth.min(60.0);
            }
            return BaseSample {
                height: level - depth,
                water: level,
                shore_m: shore * 1e3,
                storm: g.bilinear4(&self.fields, q)[2],
                river_level: f32::NAN,
                river_m: f32::INFINITY,
                ..BaseSample::default()
            };
        }
        let [lo, range, energy, shelter] = g.bilinear4(&self.fields, q);
        let storm = energy * (1.0 - 0.75 * shelter);
        let plains = self.chasms.local(p);
        let sp = plains.inside;

        // Crests lean away from the Origin's wind scour: pushing them east by an amount that
        // grows with height above the valley steepens storm faces and stretches lee slopes. The
        // push weakens in steep country, where it would fold the surface over itself.
        let (mut h, mut gx, mut gy) = self.parent(q);
        let push = 2.6 * energy / (1.0 + range / 900.0);
        if push > 0.02 {
            let push = push * smoothstep(0.02, 0.04, push);
            let lean = push * (h - lo).clamp(0.0, 900.0);
            (h, gx, gy) = self.parent(q - DVec2::new(lean as f64, 0.0));
            gx *= 1.0 - (push * gx).clamp(-0.6, 0.6);
        }
        let mut pos = ((h - lo) / (range + 20.0)).clamp(0.0, 1.0);
        // High ground is broken rock even where the solved relief between nodes is modest.
        let high = smoothstep(450.0, 2_100.0, h);
        let relief = (range / 7_000.0).max(0.15 * high);
        let alpine = smoothstep(0.04, 0.17, relief);
        let calm = 1.0 - 0.85 * plains.plateau;

        let facing = |gx: f32| (gx / 0.05).clamp(-1.0, 1.0);
        let patch = noise_pair(SEED ^ 20, p / 35_000.0).0;
        let patch = 0.3 + 0.7 * smoothstep(-0.25, 0.35, patch);
        // Authored flats have hardly any solved relief; everything else is at least rolling.
        let rolling = smoothstep(0.0028, 0.0070, relief);
        let s0 = (0.024 + 0.052 * rolling) * patch * calm;
        let drive = s0 + 4.2 * relief / (1.0 + 4.2 * relief) * calm;
        // Side valleys the solver's nodes are too far apart to hold, deeper the more hilly the
        // country; mountains are left to their gullies.
        let hilly = smoothstep(0.006, 0.030, relief) * (1.0 - alpine);
        // Little above the water there is no room for deep hollows.
        let room = 0.2 + 0.8 * smoothstep(0.0, 170.0, h - level);
        let drive = drive * room;
        let fold = (s0 * 0.8 + 0.9 * relief * calm + (0.023 + 0.85 * relief) * hilly * calm) * room;
        for (k, wl) in [5_200.0f32, 2_300.0].into_iter().enumerate() {
            let w = nw(wl);
            if w > 0.001 {
                let n = noised(SEED ^ (21 + k as u64), p / wl as f64);
                let amp = fold * wl * [0.34, 0.42][k] * w;
                h += n.0 * amp;
                gx += n.1 * amp / wl;
                gy += n.2 * amp / wl;
            }
        }
        // Knolls and dips of one to two kilometres on open country. Hills and mountains get gullies instead.
        let flat = self
            .plains
            .iter()
            .enumerate()
            .fold(0.0f32, |f, (n, &(center, radius_km))| {
                f.max(soft_disc(
                    p,
                    center,
                    radius_km * 1e3,
                    SEED ^ (70 + n as u64),
                ))
            });
        let knolls =
            (0.032 + 0.020 * hilly) * (0.75 + 0.25 * patch) * calm * (1.0 - flat) * (1.0 - alpine);
        for (k, (wl, amp)) in [(1_900.0f32, 0.34f32), (980.0, 0.40)]
            .into_iter()
            .enumerate()
        {
            let amp = amp * knolls * wl * nw(wl);
            if amp > 0.02 {
                let n = noised(SEED ^ (27 + k as u64), p / wl as f64);
                h += n.0 * amp;
                gx += n.1 * amp / wl;
                gy += n.2 * amp / wl;
            }
        }

        // `lee` is +1 on slopes facing west (away from the storms), -1 on slopes facing east,
        // judged at kilometre scale and before valleys are cut: where it flips within a few metres
        // the storm grooves would end in a wall.
        let lee = facing(gx);

        // Valleys: a floor that widens with discharge and gentle fall, and sides as steep as the
        // country allows, so gorges stay V-shaped and valley width follows from depth.
        let side = 0.035 + 0.55 * smoothstep(0.012, 0.13, relief);
        let site = ValleySite {
            h,
            side,
            vary: 1.0 + 1.1 * noise_pair(SEED ^ 25, p / 6_500.0).0,
            // Valleys open out over the last stretch to the sea.
            mouth: 1.0 + 1.8 * (1.0 - smoothstep(2.0, 32.0, far)),
            round: 3.0 + 60.0 * relief,
            cell,
        };
        let reach = self.river(q, &site);
        let mut open = 1.0f32;
        if let Some(v) = &reach {
            let cut = &v.cut;
            h = v.bank(h - cut.depth);
            gx += (cut.away.0 * cut.grade - gx) * cut.k;
            gy += (cut.away.1 * cut.grade - gy) * cut.k;
            open = v.open;
            pos = pos.max(smoothstep(0.0, 500.0, cut.out) * 0.6 * cut.k);
        }

        // Crem fills hollows on lee slopes; on open ground wind erases rain gullies.
        let texture = 1.0 - energy * 0.80 * lee.max(0.0);
        let rain = texture * (1.0 - 0.55 * storm);
        let gain = 0.25 + 0.10 * alpine;
        let (mut dx, mut dy) = (gx, gy);
        for (k, wl) in [2_600.0f32, 1_250.0, 600.0, 290.0, 140.0, 68.0]
            .into_iter()
            .enumerate()
        {
            let w = nw(wl);
            if w <= 0.001 {
                break;
            }
            let s = length(dx, dy);
            // Relief-proportional, saturating so octaves cannot run away; fades on flat ground
            // and valley floors, and to nothing where the slope has no direction.
            let turn = [0.45, 0.30, 0.16, 0.10, 0.07, 0.07][k] * drive;
            let level = s * s / (s * s + turn * turn);
            let amp = gain
                * [1.0, 1.0, 0.8, 0.65, 0.6, 0.6][k]
                * if wl < 1_000.0 { rain } else { texture }
                * wl
                * drive
                * (0.35 + 0.65 * s / (s + 0.4 * drive))
                * (0.2 + 0.8 * pos)
                * level
                * open
                * w;
            if amp < 0.0006 * wl {
                continue;
            }
            // Later octaves follow this gradient. A hard cut here can
            // rotate their gullies abruptly, even for small amplitudes.
            let amp = amp * smoothstep(0.0006 * wl, 0.0012 * wl, amp);
            // Real gullies wander off the fall line and differ in strength.
            let (turn, vigour) = noise_pair(SEED ^ (100 + k as u64), p / (wl as f64 * 2.3));
            let (ax, ay) = (-dy - dx * turn * 1.3, dx - dy * turn * 1.3);
            let inv = 1.0 / length(ax, ay).max(1e-6);
            let dir = (ax * inv, ay * inv);
            let amp = amp * (1.0 + 1.3 * vigour).max(0.15);
            let n = gully(
                SEED ^ (31 + k as u64),
                p / wl as f64,
                dir,
                (0.35 + 0.6 * alpine) * [1.0, 0.95, 0.8, 0.6, 0.45, 0.3][k],
                self.turns[k],
            );
            h += n.0 * amp;
            dx += FOLLOW * n.1 * amp / wl;
            dy += FOLLOW * n.2 * amp / wl;
        }

        // Storm work on rock: grooves along the wind, then leaned scarps.
        if storm > 0.03 {
            // Fade in from zero at the early-out. Even at 3% strength the
            // first grooves can cut a ten-metre step across a sheltered slope.
            let storm = storm * smoothstep(0.03, 0.06, storm);
            // Streamlines bend gently, so grooves are not ruled lines.
            let bend = noise_pair(SEED ^ 80, p / 26_000.0).0 as f64 * 2_600.0
                + noise_pair(SEED ^ 81, p / 5_200.0).0 as f64 * 330.0;
            // Hard bare country is cut, crem flats are not.
            let bare = 0.40 + 0.60 * smoothstep(-0.2, 0.3, noised(SEED ^ 82, p / 9_000.0).0);
            let face = (0.55 + 0.95 * (-lee).max(0.0) - 0.53 * lee.max(0.0)) * bare * calm;
            let cut = storm * face * (0.55 + 0.45 * pos) * open * room;
            for (k, (wl, amp)) in [
                (2_100.0f32, 190.0f32),
                (640.0, 74.0),
                (230.0, 38.0),
                (84.0, 14.0),
                (30.0, 4.2),
            ]
            .into_iter()
            .enumerate()
            {
                let w = nw(wl);
                if w <= 0.001 {
                    break;
                }
                let depth = amp * cut * w;
                if depth < 0.05 {
                    continue;
                }
                let u = p.x / (wl as f64 * 7.5) + k as f64 * 17.0;
                let n = noise_pair(
                    SEED ^ (83 + k as u64),
                    DVec2::new(u, (p.y + bend) / wl as f64),
                )
                .0;
                // Rounded ribs between sharp-bottomed grooves.
                let t = 1.0 - (n * n + 0.0012).sqrt() * 2.6;
                h -= t.max(-0.4) * amp * cut * w * smoothstep(0.05, 0.10, depth);
            }
            // Scarp country comes in patches and dies out quickly as the storms weaken.
            let patchy = smoothstep(-0.25, 0.35, noised(SEED ^ 88, p / 6_500.0).0);
            let tall = 0.22 + 0.78 * smoothstep(0.012, 0.07, relief);
            let bed = open
                * room
                * storm.powf(1.6)
                * calm
                * (0.35 + 0.95 * patchy)
                * (1.0 - 0.6 * lee.max(0.0));
            for (k, (wl, amp)) in [
                (2_300.0f32, 250.0f32),
                (900.0, 135.0),
                (340.0, 48.0),
                (125.0, 13.0),
            ]
            .into_iter()
            .enumerate()
            {
                // Scarps are much narrower than the wavelength.
                let w = if wl >= cell * 7.0 {
                    1.0
                } else {
                    smoothstep(cell * 2.5, cell * 7.0, wl)
                };
                if w <= 0.001 {
                    break;
                }
                let at = DVec2::new(p.x + bend * 0.5, p.y + bend) / wl as f64;
                // Plains keep only low steps; tall scarps need hilly ground to be cut from.
                let tall = if wl > 600.0 { tall } else { 0.5 + 0.5 * tall };
                let amp = amp * bed * tall * w;
                if amp > 0.0008 * wl {
                    let amp = amp * smoothstep(0.0008 * wl, 0.0016 * wl, amp);
                    h += leaned_ridge(SEED ^ (90 + k as u64), at) * amp;
                }
            }
        }
        for (k, (wl, amp)) in [(75.0f32, 1.5f32), (22.0, 0.55)].into_iter().enumerate() {
            let w = nw(wl);
            if w > 0.001 {
                h += noised(SEED ^ (41 + k as u64), p / wl as f64).0 * amp * w * texture;
            }
        }

        // Beach and coastal flat rise gently from the water; high ground ends in a cliff.
        if shore < 2.0 || (h - level < 45.0) {
            // Raised beaches: a low step some way behind the shore, on some coasts.
            let (a, b) = noise_pair(SEED ^ 71, p / 17_000.0);
            let back = 1.6 + 3.2 * a;
            let step = 9.0
                * smoothstep(-0.1, 0.2, b)
                * smoothstep(back, back + 0.18, shore)
                * smoothstep(0.3, 1.0, shore)
                * open;
            let beach = level
                + 0.4
                + 2.2 * shore.min(1.5)
                + 0.12 * shore.min(40.0)
                + step
                + 1.8 * noise_pair(SEED ^ 72, p / 1_700.0).0 * smoothstep(0.3, 2.0, shore) * open;
            if shore < 2.0 {
                let steep = smoothstep(28.0, 100.0, h - level);
                let t = smoothstep(0.0, 1.5 - 1.36 * steep, shore);
                h = beach + (h - beach) * t;
            }
            // Low ground flattens towards the water table instead of being cut off by it.
            let above = h - beach;
            let soft = 1.0 + 3.0 * smoothstep(0.0, 2.0, shore);
            if above < 6.0 * soft {
                h = beach + soft * (above / soft).exp().ln_1p();
            }
        }

        let mut out = BaseSample {
            water: f32::NAN,
            shore_m: shore * 1e3,
            storm,
            lee,
            lait: energy.sqrt() * shelter * (1.0 - pos) * smoothstep(0.0, 0.4, lee + 0.4),
            alpine,
            river_level: f32::NAN,
            river_m: f32::INFINITY,
            river_width: 0.0,
            slope: length(dx, dy),
            ..BaseSample::default()
        };
        let mut rest = f32::INFINITY;
        if let Some(v) = &reach {
            let r = &mut v.channel();
            h = v.level_floors(h);
            // No bank is a straight line.
            if r.drop == 0.0 && r.d < r.floor + 300.0 {
                let amp = (0.05 * r.width).min(7.0);
                let n = |k: u64, wl: f64| {
                    noise_pair(SEED ^ k, p / wl).0 * relief_weight(cell, wl as f32)
                };
                r.d = (r.d + amp * (n(76, 190.0) + 0.45 * n(77, 47.0))).max(0.0);
            }
            r.drop *= 1.0 - smoothstep(40.0, 160.0, cell);
            if r.drop > 0.0 {
                // The gorge below a waterfall, with a plunge pool at its head.
                let open = r.since / 55.0;
                r.width *= 1.0 + 0.45 * open * (1.0 - open).exp();
                // A steep face rather than a jump, which no mesh could follow.
                r.drop *= smoothstep(0.0, 5.0, r.since);
                let foot = 0.5 * r.width + 7.0;
                let wall = 10.0 + 0.45 * r.drop;
                let ragged = 7.0 * noise_pair(SEED ^ 74, p / 60.0).0;
                let w = 1.0 - smoothstep(foot, foot + wall, r.d + ragged);
                h -= r.drop * w;
                r.level -= r.drop;
                out.slope = out.slope.max(r.drop / wall * 4.0 * w * (1.0 - w));
            }
            // White water just above the lip and below the foot, also at a chasm's edge.
            let near = |up: f32, down: f32| {
                smoothstep(-40.0, 0.0, up) * (1.0 - smoothstep(20.0, 130.0, down))
            };
            r.fall = r
                .fall
                .max(0.055 * near(r.since, r.since).max(near(-r.rest, 0.0)));
            let half = r.width * 0.5;
            if r.d < half && !r.past {
                let depth = (1.0 + r.width * 0.012).min(9.0);
                let bed = r.level - depth * (1.0 - (r.d / half).powi(2));
                // Too narrow for this spacing: fade the channel instead of aliasing it.
                h += (bed - h) * site.seen(r);
            }
            if r.d < r.floor + 300.0 && !r.past {
                (out.river_level, out.river_m, out.river_width) = (r.level, r.d, r.width);
                out.river_fall = r.fall;
                rest = r.rest;
            }
        }
        if sp > 0.0 {
            let c = self.chasms.sample_local(p, cell, plains);
            let (mut depth, mut floor) = (c.depth_m, c.floor);
            if out.river_m < f32::INFINITY {
                // Chasms close up at a river's banks, except the one it falls into at its end;
                // there only shallow cracks are silted up.
                let half = out.river_width * 0.5;
                let upstream = smoothstep(60.0, 200.0, rest);
                let shallow = 1.0 - smoothstep(0.6 * SWALLOW_M, 0.9 * SWALLOW_M, depth);
                let silt = (1.0 - smoothstep(half + 5.0, half + 70.0, out.river_m))
                    * shallow.max(upstream);
                depth *= 1.0 - silt;
                floor *= 1.0 - silt;
                if depth > 3.0 {
                    (out.river_level, out.river_m) = (f32::NAN, f32::INFINITY);
                    (out.river_width, out.river_fall) = (0.0, 0.0);
                }
            }
            h -= depth;
            for (centre, radius, level, foot) in &self.pools {
                let (a, b) = noise_pair(SEED ^ 75, p / 70.0);
                let d = p.distance(*centre) as f32 + radius * (0.45 * a + 0.12 * b);
                // Only on the chasm floor, not up its walls.
                if d < radius + 60.0 && h < level + 3.0 {
                    (out.river_level, out.river_m) = (*level, d);
                    out.river_width = 2.0 * radius;
                    out.river_fall =
                        0.05 * (1.0 - smoothstep(0.35, 1.0, p.distance(*foot) as f32 / radius));
                    if d < *radius {
                        h = h.min(level - 2.5 * (1.0 - (d / radius).powi(2)));
                    }
                }
            }
            out.chasm = floor;
        }
        out.height = h.max(level.min(1.0));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gully_pivots_survive_octave_and_coordinate_collisions() {
        let seed = SEED ^ 31;
        let expected = make_pivots(seed, -2, 11);
        PIVOTS.with(|cells| {
            let at = |s, x, y| lattice(cells, s, x, y, make_pivots);
            assert_eq!(at(seed, -2, 11), expected);
            assert_ne!(at(seed, -2, 12), expected);
            assert_ne!(at(seed + cells.len() as u64, -2, 11), expected);
            assert_eq!(at(seed, -2, 11), expected);
        });
    }
}
