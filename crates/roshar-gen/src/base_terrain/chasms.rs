//! Shattered Plains chasm network as one hierarchical field.
//!
//! Small Voronoi cells are the building blocks. Each belongs to a block of about 750 m, a mid group
//! of 1.4 km, a major group of 6 km and a great group of 19 km. Every mid group is a single
//! plateau, a few block-sized ones, or fully broken into cells, depending on where it lies: whole
//! in the west, broken toward the centre. A chasm runs wherever two cells belong to different
//! plateaus, so chasms always close around plateaus and always join each other. The coarsest group
//! that differs sets the width, which puts canyons on the same lines as cracks. Coarse sampling
//! averages each tier over the footprint and hands over to its mean once it is too fine to draw.

use std::cell::RefCell;

use glam::DVec2;
use roshar_lore::terrain::ShatteredPlainsControl;

use super::SEED;
use super::amplify::noise_pair;
use crate::noise::cell_of;
use crate::noise::{hash2, smoothstep, u64_to_f32};

/// Cell size of each tier, coarse to fine: great, major, mid, block, fine.
const SIZE_M: [f64; 5] = [19_000.0, 6_200.0, 1_400.0, 760.0, 430.0];
const FINE: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChasmSample {
    /// Metres to subtract from the plateau surface.
    pub depth_m: f32,
    /// `0` plateau top, `1` chasm floor.
    pub floor: f32,
    /// `0..1` membership of chasm country.
    pub inside: f32,
}

/// Local character of the plains at a point.
#[derive(Clone, Copy)]
pub(super) struct Local {
    pub(super) inside: f32,
    /// The unfractured plateau continues a little beyond the last chasms.
    pub(super) plateau: f32,
    /// `0` at the rim, `1` at the centre.
    centre: f32,
    /// `0..1` toward the stormward (east) side.
    east: f32,
}

#[derive(Clone, Debug)]
pub struct ChasmField {
    center: DVec2,
    radius: f64,
    /// Tells fields apart in the per-thread memo.
    key: u64,
}

#[derive(Clone, Copy, PartialEq)]
struct Cell {
    id: (i64, i64),
    at: DVec2,
}

fn cell(seed: u64, size: f64, x: i64, y: i64) -> Cell {
    let h = hash2(seed, x, y);
    let j = |v: u64| (v & 0xffff) as f64 / 65_536.0 * 0.86 + 0.07;
    Cell {
        id: (x, y),
        at: DVec2::new(x as f64 + j(h), y as f64 + j(h >> 16)) * size,
    }
}

fn nearest(seed: u64, size: f64, p: DVec2) -> Cell {
    let (cx, cy, ..) = cell_of(p / size);
    let mut best = (f64::MAX, cell(seed, size, cx, cy));
    for y in cy - 1..=cy + 1 {
        for x in cx - 1..=cx + 1 {
            let c = cell(seed, size, x, y);
            let d = c.at.distance_squared(p);
            if d < best.0 {
                best = (d, c);
            }
        }
    }
    best.1
}

fn seed_of(tier: usize) -> u64 {
    SEED ^ (0xC1 + 0x10 * tier as u64)
}

/// Id of the group a cell belongs to at every tier up to its own.
type Family = [(i64, i64); 5];

/// Cells looked up lately. Neighbouring samples share nearly all of them; the lookup is a pure
/// function of the field (first entry) and cell, so a hit changes nothing but the cost.
type Memo = [Option<(u64, u8, (i64, i64), Family, usize)>; 512];
thread_local! {
    static MEMO: RefCell<Box<Memo>> = RefCell::new(Box::new([None; 512]));
}

/// A real Voronoi edge, clipped to its two junctions. Extending the
/// perpendicular bisector past either junction cuts a second, spurious
/// cliff when the closest site changes.
#[derive(Clone, Copy)]
struct Edge {
    a: DVec2,
    delta: DVec2,
    len2: f64,
    width: f32,
    tier: u8,
}

impl Edge {
    fn distance_sq(&self, p: DVec2) -> f64 {
        let pa = p - self.a;
        if self.len2 < 1e-9 {
            return pa.length_squared();
        }
        let t = (pa.dot(self.delta) / self.len2).clamp(0.0, 1.0);
        p.distance_squared(self.a + self.delta * t)
    }
}

fn base_width(tier: usize, h: f32) -> f32 {
    [430.0, 190.0, 74.0, 36.0, 26.0][tier] * (0.55 + 0.6 * h + 0.9 * h.powi(5))
}

// A site is at most 0.93 of a lattice spacing from any point of its
// square on either axis. Thus even a corner of its Voronoi cell is
// within 1.32 spacings, and no site over twice that far can clip it.
const RADIUS: f64 = 1.32;
/// Fraction of cell size at which a tier has fully faded to its mean.
/// Wider pixel footprints already span most of the fine fractures.
const AVERAGE_AT: f32 = 0.59;
const MAX_WIDEN: f32 = 2.1;

#[derive(Default)]
struct Neighbourhood {
    edges: Vec<Edge>,
    tops: Vec<(DVec2, f32, f32)>,
}

type CacheKey = (u64, usize, i64, i64);
type LocalCache<T> = Vec<(Option<CacheKey>, T)>;

fn cached<T>(cache: &mut LocalCache<T>, key: CacheKey, fill: impl FnOnce(&mut T)) -> &T {
    let (_, level, x, y) = key;
    let slot = (y.wrapping_mul(113) + x + level as i64 * 347) as usize % cache.len();
    let (old, value) = &mut cache[slot];
    if *old != Some(key) {
        fill(value);
        *old = Some(key);
    }
    value
}

// Bounded, worker-local caches. Adjacent squares reuse their owners'
// clipped edges, and every point within a square reuses its candidate list.
thread_local! {
    static EDGES: RefCell<LocalCache<Vec<Edge>>> = RefCell::new(vec![(None, Vec::new()); 1024]);
    static NEARBY: RefCell<LocalCache<Neighbourhood>> = RefCell::new(std::iter::repeat_with(Default::default).take(256).collect());
}

impl ChasmField {
    fn edges(&self, level: usize, home: Cell, out: &mut Vec<Edge>) {
        out.clear();
        let size = SIZE_M[level];
        let r = RADIUS * size;
        let (family, split) = self.family(level, home);
        let mut candidates = [home; 48];
        let mut count = 0;
        for dy in -3..=3 {
            for dx in -3..=3 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let n = cell(seed_of(level), size, home.id.0 + dx, home.id.1 + dy);
                if n.at.distance_squared(home.at) < 4.0 * r * r {
                    candidates[count] = n;
                    count += 1;
                }
            }
        }
        let candidates = &candidates[..count];
        'next: for &n in candidates {
            // Emit each segment only once.
            if n.id <= home.id {
                continue;
            }
            let (other, _) = self.family(level, n);
            let Some(tier) = (0..=split.min(level)).find(|&i| family[i] != other[i]) else {
                continue;
            };
            let delta = n.at - home.at;
            let mid = home.at + 0.5 * delta;
            let along = delta.perp().normalize();
            let limit = (r * r - 0.25 * delta.length_squared()).sqrt();
            let (mut lo, mut hi) = (-limit, limit);
            // Keep the part of mid + t*along which is closer to home
            // than to any third site. Each test is one linear inequality.
            for c in candidates {
                if n.id == c.id {
                    continue;
                }
                let v = c.at - home.at;
                let k = along.dot(v);
                let bound = 0.5 * v.dot(v - delta);
                if k > 0.0 {
                    hi = hi.min(bound / k);
                } else if k < 0.0 {
                    lo = lo.max(bound / k);
                } else if bound < 0.0 {
                    continue 'next;
                }
                if hi <= lo {
                    continue 'next;
                }
            }
            let (a, b) = (family[tier].min(other[tier]), family[tier].max(other[tier]));
            let h = u64_to_f32(hash2(
                hash2(SEED ^ (0xE0 + tier as u64), a.0, a.1),
                b.0,
                b.1,
            ));
            let a = mid + along * lo;
            let delta = (mid + along * hi) - a;
            out.push(Edge {
                a,
                delta,
                len2: delta.length_squared(),
                width: base_width(tier, h),
                tier: tier as u8,
            });
        }
    }

    fn neighbourhood(&self, level: usize, x: i64, y: i64, out: &mut Neighbourhood) {
        let size = SIZE_M[level];
        let center = DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * size;
        let half_diag = std::f64::consts::FRAC_1_SQRT_2 * size;
        let reach = |width: f32| {
            0.5 * (MAX_WIDEN as f64 * width as f64 + AVERAGE_AT as f64 * size) + half_diag
        };
        let max_dist = reach(base_width(0, 1.0)) + RADIUS * size;
        let ring = (max_dist / size + 0.5) as i64;
        out.edges.clear();
        out.tops.clear();
        EDGES.with_borrow_mut(|cache| {
            for j in y - ring..=y + ring {
                for i in x - ring..=x + ring {
                    let owner = cell(seed_of(level), size, i, j);
                    let d2 = owner.at.distance_squared(center);
                    if d2 > max_dist * max_dist {
                        continue;
                    }
                    if level > 2 && d2 <= (RADIUS * size + half_diag).powi(2) {
                        let (family, split) = self.family(level, owner);
                        let id = family[split];
                        let rand = |tag: u64| {
                            u64_to_f32(hash2(SEED ^ (tag + split as u64 * 8), id.0, id.1))
                        };
                        out.tops.push((owner.at, rand(0xCA), rand(0xCB)));
                    }
                    let edges = cached(cache, (self.key, level, i, j), |v| {
                        self.edges(level, owner, v)
                    });
                    for edge in edges {
                        if edge.distance_sq(center) <= reach(edge.width).powi(2) {
                            out.edges.push(*edge);
                        }
                    }
                }
            }
        });
    }
}

/// Fraction of a footprint `c` wide, centred `d` from a border, that lies in a chasm `w` wide.
fn cover(d: f32, w: f32, c: f32) -> f32 {
    // Integrate a compact smooth kernel over the channel. The shoulder
    // flattens gradually, even if the opening is narrower than one pixel.
    let cdf = |x: f32| {
        let t = (x / c + 0.5).clamp(0.0, 1.0);
        t * t * t * (10.0 + t * (6.0 * t - 15.0))
    };
    (cdf(d + w * 0.5) - cdf(d - w * 0.5)).clamp(0.0, 1.0)
}

impl ChasmField {
    pub fn new(c: &ShatteredPlainsControl) -> Self {
        Self {
            center: c.center,
            radius: c.radius_km * 1e3,
            key: hash2(
                c.center.x.to_bits(),
                c.center.y.to_bits() as i64,
                c.radius_km.to_bits() as i64,
            ),
        }
    }

    /// Tells fields apart.
    pub(crate) fn key(&self) -> u64 {
        self.key
    }

    /// Organic membership only; cheap.
    pub fn inside(&self, p: DVec2) -> f32 {
        self.local(p).inside
    }

    pub(super) fn local(&self, p: DVec2) -> Local {
        let d = (p - self.center) / self.radius;
        let r = d.length() as f32;
        if r > 1.35 {
            return Local {
                inside: 0.0,
                plateau: 0.0,
                centre: 0.0,
                east: 0.0,
            };
        }
        let mut n = 0.0;
        for (wl, a) in [(85_000.0, 0.30f32), (17_600.0, 0.11)] {
            let v = noise_pair(SEED ^ 0xC4 ^ wl as u64, p / wl);
            let fine = noise_pair(SEED ^ 0xCD ^ wl as u64, p / (wl * 0.45));
            n += a * (v.0 + 0.6 * fine.0);
        }
        // The west rim is pinned at the warcamps: chasms open just stormward of them.
        let west = smoothstep(0.2, 0.9, -d.x as f32);
        let r2 = r * (1.05 - 0.05 * west) + n * (1.0 - 0.97 * west);
        Local {
            inside: 1.0 - smoothstep(0.82 + 0.10 * west, 1.06 - 0.075 * west, r2),
            plateau: 1.0 - smoothstep(1.02, 1.18, r2),
            centre: 1.0 - smoothstep(0.05, 0.95, r2),
            east: smoothstep(-0.15, 0.95, d.x as f32),
        }
    }

    /// Ancestry of a cell of tier `tier`, and the finest tier its mid group is broken into.
    fn family(&self, tier: usize, c: Cell) -> (Family, usize) {
        let slot = (c.id.0.wrapping_mul(31) ^ c.id.1.wrapping_mul(17) ^ tier as i64) as usize % 512;
        MEMO.with_borrow_mut(|memo| {
            if let Some((field, t, id, f, split)) = &memo[slot]
                && *field == self.key
                && *t == tier as u8
                && *id == c.id
            {
                return (*f, *split);
            }
            let mut f = [(0, 0); 5];
            let mut at = c;
            f[tier] = c.id;
            for t in (0..tier).rev() {
                at = nearest(seed_of(t), SIZE_M[t], at.at);
                f[t] = at.id;
            }
            let split = if tier > 2 { self.split(f[2]) } else { tier };
            memo[slot] = Some((self.key, tier as u8, c.id, f, split));
            (f, split)
        })
    }

    /// Finest tier into which a mid group is broken: 2 whole, 3 blocks, 4 cells.
    fn split(&self, mid: (i64, i64)) -> usize {
        let c = cell(seed_of(2), SIZE_M[2], mid.0, mid.1);
        let l = self.local(c.at);
        let broken = l.inside * (0.04 + 0.96 * l.centre.max(0.75 * l.east));
        let h = u64_to_f32(hash2(SEED ^ 0xCC, mid.0, mid.1));
        if h < broken * 0.75 {
            4
        } else if h < 0.10 + broken * 1.35 {
            3
        } else {
            2
        }
    }

    pub fn sample(&self, p: DVec2, footprint: f32) -> ChasmSample {
        self.sample_local(p, footprint, self.local(p))
    }

    pub(super) fn sample_local(&self, p: DVec2, footprint: f32, l: Local) -> ChasmSample {
        if l.inside <= 0.004 {
            return ChasmSample::default();
        }
        let c = footprint.max(1.0);
        // How much each tier is still drawn rather than averaged.
        // Spread the change over successive doublings of the footprint.
        // A linear ramp in metres drops most of the fine network in one LOD.
        let draw = |tier: usize| {
            let ratio = c / SIZE_M[tier] as f32;
            1.0 - smoothstep(0.085, AVERAGE_AT.sqrt(), ratio.sqrt())
        };

        // Chasms shoal toward the rim instead of stopping short.
        let rim = smoothstep(0.0, 0.45, l.inside);
        let depth =
            |tier: usize| [120.0f32, 96.0, 66.0, 48.0, 38.0][tier] * rim * (0.8 + 0.4 * l.centre);
        let widen = (1.0 + (MAX_WIDEN - 1.0) * l.east) * (0.35 + 0.65 * rim);
        let width = |tier: usize, h: f32| base_width(tier, h) * widen;
        // Share of mid groups broken down to each tier, for averages.
        let broken = l.inside * (0.04 + 0.96 * l.centre.max(0.75 * l.east));
        let share = |tier: usize| match tier {
            4 => (broken * 0.75).min(1.0),
            3 => (0.10 + broken * 1.35).min(1.0),
            _ => 1.0,
        };
        let mean = |tier: usize| {
            let cracks =
                depth(tier) * (2.0 * width(tier, 0.5) / SIZE_M[tier] as f32).min(0.6) * share(tier);
            if tier < FINE {
                return cracks;
            }
            // Expected lowering of worn and uneven plateau tops.
            let worn = (0.55 * l.east * l.inside - 0.125).max(0.0) * depth(2) * 0.55;
            cracks * 0.8 + worn + 4.5 * l.centre * l.inside
        };

        // Bend the borders so no wall is a straight Voronoi edge.
        let mut q = p;
        for (k, (wl, a)) in [
            (15_000.0, 2_600.0),
            (4_300.0, 620.0),
            (900.0, 120.0),
            (260.0, 42.0),
            (70.0, 9.0),
        ]
        .into_iter()
        .enumerate()
        {
            // Bends much smaller than the footprint cannot be seen.
            if (a as f32) * 4.0 > c {
                let n = noise_pair(SEED ^ (0xD0 + k as u64), p / wl);
                q += DVec2::new(n.0 as f64, n.1 as f64) * a * std::f64::consts::SQRT_2;
            }
        }

        // A wall has to span more than one vertex interval. At very coarse
        // scales keep the footprint integral of the narrowest cracks.
        let wall = (5.0f32.powi(2) + (17.0 * footprint).min(48.0).powi(2))
            .sqrt()
            .max(c);
        let draw_tier = |level: usize| -> (f32, f32) {
            let (x, y, ..) = cell_of(q / SIZE_M[level]);
            NEARBY.with_borrow_mut(|cache| {
                let near = cached(cache, (self.key, level, x, y), |v| {
                    self.neighbourhood(level, x, y, v)
                });
                let mut carve = 0.0f32;
                let mut bottom = 0.0f32;
                let mut fill = 0.0f32;
                for edge in &near.edges {
                    let w = edge.width * widen;
                    let d2 = edge.distance_sq(q);
                    if d2 < (0.5 * (w + wall) as f64).powi(2) {
                        let contribution = cover(d2.sqrt() as f32, w, wall);
                        let cut = contribution * depth(edge.tier as usize);
                        if cut > carve {
                            (carve, bottom) = (cut, contribution);
                        }
                        fill = fill.max(contribution / cover(0.0, w, wall).max(0.0001));
                    }
                }
                // One top per plateau. Fade to the shared floor from both
                // sides, including where a narrow crack is sub-pixel.
                if level > 2 && fill < 1.0 {
                    let (mut closest, mut h, mut h2) = (f64::MAX, 0.0, 0.0);
                    for &(at, a, b) in &near.tops {
                        let d = q.distance_squared(at);
                        if d < closest {
                            (closest, h, h2) = (d, a, b);
                        }
                    }
                    let worn = smoothstep(0.0, 0.25, 0.55 * l.east * l.inside - h);
                    let drop = worn * depth(2) * (0.25 + 0.6 * h2) + 9.0 * l.centre * l.inside * h2;
                    carve += (1.0 - fill) * drop;
                }
                (carve, bottom)
            })
        };
        // Tiers the level can draw, plus the mean of the finer ones, blended across the hand-over.
        let (mut depth_m, mut bottom) = (0.0, 0.0);
        let mut left = 1.0f32;
        for level in [4, 2, 1, 0] {
            let k = draw(level);
            if left * k > 0.06 {
                let finer = (level + 1..5).map(mean).sum::<f32>();
                let (carve, at) = draw_tier(level);
                depth_m += left * k * (carve + finer);
                bottom += left * k * at;
                left *= 1.0 - k;
                if left == 0.0 {
                    break;
                }
            }
        }
        if left > 0.0 {
            depth_m += left * (0..5).map(mean).sum::<f32>();
        }
        // From afar only the deep chasms count; close up each has its own floor.
        let deep = (depth_m / depth(2).max(1.0)).clamp(0.0, 1.0);
        let own =
            bottom * smoothstep(8.0, 22.0, depth_m) * (1.0 - smoothstep(3.0, 12.0, footprint));
        ChasmSample {
            depth_m,
            floor: deep.max(own) * l.inside.min(1.0),
            inside: l.inside,
        }
    }
}
