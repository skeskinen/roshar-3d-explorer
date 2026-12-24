//! Where houses, gardens and the square of a village lie: two lanes meet at the square, houses face them from both
//! sides, and every other house has a garden behind it. Known for one place at a time, so that the ground can ask.

use std::f32::consts::FRAC_PI_2;

use glam::DVec2;
use roshar_pack::{Biome, SettlementKind};

use crate::{
    habitation::SiteInfo,
    noise::{grad_noise2, hash2, splitmix64, u64_to_f32},
};

/// From one house to the next along a lane.
const LOT_M: f64 = 21.0;
/// Of the lots from the middle of the lane.
const SET_BACK_M: f64 = 12.6;
/// Half the size of a garden, along the lane and away from it, and how far behind the house its middle lies.
const GARDEN_M: DVec2 = DVec2::new(8.6, 6.4);
const BEHIND_M: f64 = 17.5;

pub(crate) struct Village<'a> {
    site: &'a SiteInfo,
    /// Of the lanes, away from the square.
    dirs: [DVec2; 2],
    /// Radius of the square.
    pub square_m: f64,
    /// How far out along the lanes houses stand.
    reach_m: f64,
}

pub(crate) struct Lot {
    pub pos: DVec2,
    /// Along the lane, and away from it.
    pub axes: (DVec2, DVec2),
    pub seed: u64,
    /// The middle of its garden.
    pub garden: Option<DVec2>,
}

impl Lot {
    pub fn facing(&self) -> f32 {
        self.axes.1.to_angle() as f32 - FRAC_PI_2
    }

    /// Corners of the garden, first and last those next to the house.
    pub fn fence(&self) -> Option<[DVec2; 4]> {
        let c = self.garden?;
        let (u, v) = (self.axes.0 * GARDEN_M.x, self.axes.1 * GARDEN_M.y);
        Some([c - u - v, c - u + v, c + u + v, c + u - v])
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum VillageGround {
    Square,
    Yard,
    Garden,
    /// Nothing tall grows this near to the houses.
    Edge,
    Outside,
}

/// The villages of the Peaks lie along the shores of their lakes instead.
pub(crate) fn village(site: &SiteInfo) -> Option<Village<'_>> {
    use SettlementKind::{Hamlet, Village as Large};
    if !matches!(site.kind, Large | Hamlet) || site.biome == Biome::HorneaterPeaks {
        return None;
    }
    let some = u64_to_f32(splitmix64(site.seed as u64 ^ 0x51AA)) as f64 * std::f64::consts::TAU;
    let dir = |k: usize| {
        let lane = site.lanes[k]
            .as_ref()
            .map(|l| (l.b - l.a).normalize_or_zero());
        lane.unwrap_or(DVec2::from_angle(some + 2.7 * k as f64))
    };
    Some(Village {
        site,
        dirs: [dir(0), dir(1)],
        square_m: if site.kind == Large { 19.0 } else { 12.0 },
        reach_m: site.radius_m as f64 * 0.56,
    })
}

impl Village<'_> {
    /// Away from both lanes, where the largest house stands.
    pub fn aside(&self) -> DVec2 {
        let sum = self.dirs[0] + self.dirs[1];
        if sum.length() > 0.2 {
            -sum.normalize()
        } else {
            self.dirs[0].perp()
        }
    }

    pub fn hall(&self) -> DVec2 {
        self.site.pos + self.aside() * (self.square_m + 7.0)
    }

    pub fn cistern(&self) -> (DVec2, f32) {
        (
            self.site.pos - self.aside() * self.square_m * 0.62,
            self.square_m as f32 * 0.27,
        )
    }

    fn slots(&self) -> i64 {
        ((self.reach_m - self.first()) / LOT_M).floor() as i64 + 1
    }

    fn first(&self) -> f64 {
        self.square_m + 11.0
    }

    fn lot(&self, lane: usize, i: i64, side: i64) -> Option<Lot> {
        if !(0..self.slots()).contains(&i) {
            return None;
        }
        let seed = hash2(
            self.site.seed as u64 ^ 0xF00D_1A4E,
            i * 2 + side,
            lane as i64,
        );
        let more = |k: u64| u64_to_f32(splitmix64(seed ^ k)) as f64;
        if more(1) < 0.12 {
            return None;
        }
        let along = self.dirs[lane];
        let away = along.perp() * if side == 0 { 1.0 } else { -1.0 };
        let s = self.first() + i as f64 * LOT_M + (more(2) - 0.5) * 3.0;
        let pos = self.site.pos + along * s + away * (SET_BACK_M + 2.8 * more(3));
        Some(Lot {
            pos,
            axes: (along, away),
            seed,
            garden: (more(4) < 0.55).then(|| pos + away * BEHIND_M),
        })
    }

    pub fn lots(&self) -> impl Iterator<Item = Lot> {
        (0..2).flat_map(move |lane| {
            (0..self.slots())
                .flat_map(move |i| (0..2).filter_map(move |side| self.lot(lane, i, side)))
        })
    }

    pub fn ground(&self, xy: DVec2) -> VillageGround {
        use VillageGround::*;
        let to = xy - self.site.pos;
        if to.length() > self.reach_m + 48.0 {
            return Outside;
        }
        let seed = self.site.seed as u64 ^ 0x4A11_7777;
        let fray = grad_noise2(seed, xy / 11.0) as f64 * 2.6 + grad_noise2(seed, xy / 3.7) as f64;
        if to.length() < self.square_m + fray * 0.5 {
            return Square;
        }
        let mut best = Outside;
        let better = |a: VillageGround, b: VillageGround| if (a as u8) < b as u8 { a } else { b };
        for (lane, dir) in self.dirs.iter().enumerate() {
            let (s, t) = (to.dot(*dir), to.dot(dir.perp()));
            if s > 0.0 && s < self.reach_m + 14.0 {
                if t.abs() < 6.5 + fray {
                    best = better(Yard, best);
                } else if t.abs() < 20.0 {
                    best = better(Edge, best);
                }
            }
            let side = i64::from(t < 0.0);
            let i = ((s - self.first()) / LOT_M).round() as i64;
            for i in i - 1..=i + 1 {
                let Some(lot) = self.lot(lane, i, side) else {
                    continue;
                };
                let of =
                    |c: DVec2| DVec2::new((xy - c).dot(lot.axes.0), (xy - c).dot(lot.axes.1)).abs();
                if (of(lot.pos) - DVec2::new(8.6, 8.8)).max_element() < fray {
                    best = better(Yard, best);
                }
                if let Some(c) = lot.garden {
                    let out = (of(c) - GARDEN_M).max_element();
                    if out < 0.0 {
                        best = better(Garden, best);
                    } else if out < 7.0 {
                        best = better(Edge, best);
                    }
                }
            }
        }
        if (xy - self.hall()).length() < 15.0 + fray {
            best = better(Yard, best);
        }
        best
    }
}
