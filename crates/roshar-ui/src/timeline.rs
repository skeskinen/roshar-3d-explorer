//! The timeline: where every event stands on it, and which part of it is showing.
//!
//! Centuries are squeezed together and busy weeks spread out. The distances are those of the 17th
//! Shard's interactive map (MIT licence, see `world/lore/LICENSE-roshar-map`).

use roshar_pack::{RosharDate, WorldPack};

/// Years that are always marked, up to where the books begin to be told.
const ANCHOR_YEARS: [i32; 12] = [
    -20_000, -10_000, -5_000, -1_000, 1, 1_000, 1_120, 1_130, 1_140, 1_150, 1_160, 1_165,
];
/// From this year on every month has its room.
const DETAILED: i32 = 1173;
/// Between events of one week, or of a month if no more is known.
const TIE: f32 = 30.0;
const MONTH: f32 = 60.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// Index into `Lore::entries`.
    pub entry: usize,
    pub at: f32,
    /// As of the event.
    pub tags: Vec<u16>,
    /// Not to be seen.
    pub hidden: bool,
    /// Passed over by `step`.
    pub skipped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    pub year: i32,
    /// 1 where the year begins.
    pub month: u8,
    pub at: f32,
    /// Named even where it is crowded.
    pub anchor: bool,
}

/// Positions are interface pixels from the first event.
#[derive(Clone, Debug)]
pub struct Timeline {
    pub marks: Vec<Mark>,
    pub ticks: Vec<Tick>,
    /// Dates in years and where they are, both ascending.
    scale: Vec<(f64, f32)>,
    /// What stands under the needle, and where that is going.
    pub at: f32,
    goal: f32,
    /// The date that was gone to, until it moves on.
    asked: Option<RosharDate>,
}

/// Years since year 0, with the months, weeks and days as a fraction.
fn years(d: RosharDate) -> f64 {
    let part = |v: u8| (v.max(1) - 1) as f64;
    d.year as f64 + part(d.month) / 10.0 + part(d.week) / 100.0 + part(d.day) / 500.0
}

/// How far apart years without events in between are.
fn gap(from: i32, to: i32) -> f32 {
    match to - from {
        100.. => 400.0,
        5.. => 100.0,
        n @ 2.. => n as f32 * 50.0,
        _ => 0.0,
    }
}

impl Timeline {
    pub fn new(world: &WorldPack) -> Self {
        let events: Vec<(usize, RosharDate)> = (world.lore.entries.iter().enumerate())
            .filter_map(|(i, e)| Some((i, e.event()?.date)))
            .collect();
        let mut line = Self {
            marks: Vec::new(),
            ticks: Vec::new(),
            scale: Vec::new(),
            at: 0.0,
            goal: 0.0,
            asked: None,
        };
        let mut of_events: Vec<i32> = events.iter().map(|e| e.1.year).collect();
        of_events.dedup();
        let mut end = 0.0;
        for pair in ANCHOR_YEARS.windows(2) {
            end = line.year(pair[0], end, &events);
            let (start, way) = (end, gap(pair[0], pair[1]));
            let mut used = 0.0;
            for &year in of_events
                .iter()
                .filter(|y| (pair[0] + 1..pair[1]).contains(y))
            {
                let share = (year - pair[0]) as f32 / (pair[1] - pair[0]) as f32;
                let at = start + used + (way * share).trunc();
                used += line.year(year, at, &events) - at;
            }
            end = start + way + used;
        }
        let newest = ANCHOR_YEARS[ANCHOR_YEARS.len() - 1];
        let mut last = newest;
        end = line.year(last, end, &events);
        for &year in of_events.iter().filter(|&&y| y > newest) {
            end = line.year(year, end + gap(last, year), &events);
            last = year;
        }
        for mark in &mut line.marks {
            let event = world.lore.entries[mark.entry].event();
            mark.tags = event.map_or_else(Vec::new, |e| e.tags.clone());
        }
        line
    }

    /// Lay out one year from `start`. Returns where it ends.
    fn year(&mut self, year: i32, start: f32, events: &[(usize, RosharDate)]) -> f32 {
        let events: Vec<_> = events.iter().filter(|e| e.1.year == year).collect();
        self.ticks.push(Tick {
            year,
            month: 1,
            at: start,
            anchor: ANCHOR_YEARS.contains(&year) || year >= DETAILED,
        });
        self.scale.push((year as f64, start));
        if events.is_empty() {
            return start + 50.0;
        }
        let mut at = start;
        for month in 1..=10_u8 {
            if year >= DETAILED && month > 1 {
                self.ticks.push(Tick {
                    year,
                    month,
                    at,
                    anchor: false,
                });
                self.scale
                    .push((year as f64 + (month - 1) as f64 / 10.0, at));
            }
            let here: Vec<_> = (events.iter())
                .filter(|e| e.1.month.max(1) == month)
                .collect();
            if here.is_empty() {
                at += if year >= DETAILED { MONTH } else { 5.0 };
                continue;
            }
            let week_of = |e: &(usize, RosharDate)| e.1.week.max(1);
            let one = here.iter().all(|e| week_of(e) == week_of(here[0]));
            let (busy, empty) = match (one, here.iter().any(|e| e.1.week > 0)) {
                (false, _) => (50.0, 5.0),
                (true, true) => (5.0, 5.0),
                (true, false) => (0.0, 0.0),
            };
            for week in 1..=10 {
                let in_week: Vec<_> = here.iter().filter(|e| week_of(e) == week).collect();
                for e in &in_week {
                    self.marks.push(Mark {
                        entry: e.0,
                        at,
                        tags: Vec::new(),
                        hidden: false,
                        skipped: false,
                    });
                    self.scale.push((years(e.1), at));
                    at += if in_week.len() > 1 { TIE } else { 0.0 };
                }
                at += if in_week.is_empty() { empty } else { busy };
            }
            at += MONTH;
        }
        // A year with one event needs no room for its months, unless they are marked.
        match (events.len(), year) {
            (1, ..=1165) => start + 40.0,
            (1, ..DETAILED) => start + 60.0,
            _ => at + 10.0,
        }
    }

    /// The last event.
    pub fn end(&self) -> f32 {
        self.marks.last().map_or(0.0, |m| m.at)
    }

    /// Where a date is, such as one typed in.
    pub fn position(&self, date: RosharDate) -> f32 {
        let wanted = years(date);
        let i = self.scale.partition_point(|&(d, _)| d < wanted - 1e-9);
        let Some(&(d1, p1)) = self.scale.get(i) else {
            return self.end();
        };
        let Some(&(d0, p0)) = i.checked_sub(1).and_then(|i| self.scale.get(i)) else {
            return 0.0;
        };
        p0 + (p1 - p0) * ((wanted - d0) / (d1 - d0).max(1e-9)).min(1.0) as f32
    }

    /// The year at a position, and the month if there is room for months.
    pub fn date(&self, at: f32) -> RosharDate {
        let i = self.scale.partition_point(|&(_, p)| p <= at);
        let (d0, p0) = self.scale[i.saturating_sub(1)];
        let date = match self.scale.get(i) {
            Some(&(d1, p1)) if i > 0 => d0 + (d1 - d0) * ((at - p0) / (p1 - p0)) as f64,
            _ => d0,
        };
        let year = (date + 1e-6).floor();
        let month = ((date - year + 1e-6) * 10.0).floor() as u8 + 1;
        RosharDate {
            year: year as i32,
            month: if year as i32 >= DETAILED { month } else { 0 },
            ..RosharDate::default()
        }
    }

    /// The event under the needle.
    pub fn current(&self) -> Option<usize> {
        let near = |m: &&Mark| !m.hidden && (m.at - self.goal).abs() < 0.5;
        self.marks.iter().find(near).map(|m| m.entry)
    }

    /// The event `steps` after the needle, or before it.
    pub fn step(&self, steps: isize) -> Option<usize> {
        let near = 0.5;
        let marks: Vec<&Mark> = self.marks.iter().filter(|m| !m.skipped).collect();
        let i = if steps > 0 {
            let after = marks.partition_point(|m| m.at < self.goal + near);
            (after as isize).saturating_add(steps - 1)
        } else {
            let before = marks.partition_point(|m| m.at <= self.goal - near);
            (before as isize).saturating_add(steps)
        };
        let last = marks.len() as isize - 1;
        (last >= 0).then(|| marks[i.clamp(0, last) as usize].entry)
    }

    /// Glide there.
    pub fn go_to(&mut self, at: f32) {
        self.asked = None;
        self.goal = at.clamp(0.0, self.end());
    }

    pub fn go_to_date(&mut self, date: RosharDate) {
        self.go_to(self.position(date));
        self.asked = Some(date);
    }

    /// The date gone to, or about what is under the needle.
    pub fn date_here(&self) -> RosharDate {
        self.asked.unwrap_or_else(|| self.date(self.at))
    }

    pub fn go_to_event(&mut self, entry: usize) {
        if let Some(mark) = self.marks.iter().find(|m| m.entry == entry) {
            self.asked = None;
            self.goal = mark.at;
        }
    }

    /// Move along with the hand.
    pub fn drag(&mut self, by: f32) {
        self.asked = None;
        self.at = (self.at + by).clamp(0.0, self.end());
        self.goal = self.at;
    }

    pub fn scroll(&mut self, by: f32) {
        self.go_to(self.goal + by);
    }

    pub fn advance(&mut self, dt: f64) {
        let left = self.goal - self.at;
        self.at = if left.abs() < 0.3 {
            self.goal
        } else {
            self.goal - left * (-9.0 * dt).exp() as f32
        };
    }
}

/// `1173.8.2.1`, `1173`, `-3300`: a year with as much after it as wanted.
pub fn parse_date(text: &str) -> Option<RosharDate> {
    let mut parts = text.trim().split('.');
    let year = parts.next()?.parse().ok()?;
    let mut rest = [0_u8; 3];
    for (i, part) in parts.enumerate() {
        *rest.get_mut(i)? = part.parse().ok().filter(|&v| v > 0)?;
    }
    let [month, week, day] = rest;
    let date = RosharDate {
        year,
        month,
        week,
        day,
    };
    date.is_valid().then_some(date)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built_world() -> Option<WorldPack> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../world/build/roshar.world"
        );
        Some(roshar_pack::codec::decode_world(&std::fs::read(path).ok()?).unwrap())
    }

    #[test]
    fn events_stand_in_order_and_can_be_told_apart() {
        let Some(world) = built_world() else {
            return;
        };
        let line = Timeline::new(&world);
        let events = world.lore.entries.iter().filter(|e| e.event().is_some());
        assert_eq!(line.marks.len(), events.count());
        for w in line.marks.windows(2) {
            assert!(w[0].entry < w[1].entry);
            assert!(w[1].at - w[0].at >= 5.0, "{:?}", w);
        }
        for w in line.scale.windows(2) {
            assert!(w[0].0 <= w[1].0 && w[0].1 <= w[1].1, "{w:?}");
        }
        for w in line.ticks.windows(2) {
            assert!(w[0].at < w[1].at, "{w:?}");
        }
        // Eighteen millennia take less room than two years of the books.
        let at = |year| {
            line.position(RosharDate {
                year,
                ..RosharDate::default()
            })
        };
        assert!(at(-20_000) == 0.0 && at(1000) - at(-20_000) < at(1175) - at(1173));
        for m in &line.marks {
            let date = world.lore.entries[m.entry].event().unwrap().date;
            assert_eq!(line.date(m.at).year, date.year);
            // Events of one date stand side by side, the first of them at the date.
            assert!(line.position(date) <= m.at);
        }
        assert_eq!(line.date(at(1140)).year, 1140);
        // A pixel is many years where there is nothing to tell.
        assert!((line.date(at(-7_000)).year + 7_000).abs() < 5);
    }

    #[test]
    fn steps_from_event_to_event_and_glides_there() {
        let Some(world) = built_world() else {
            return;
        };
        let mut line = Timeline::new(&world);
        let all: Vec<usize> = line.marks.iter().map(|m| m.entry).collect();
        assert_eq!(line.step(-1), Some(all[0]));
        for w in all.windows(2) {
            line.go_to_event(w[0]);
            assert_eq!((line.current(), line.step(1)), (Some(w[0]), Some(w[1])));
        }
        line.go_to_event(all[all.len() - 1]);
        assert_eq!(line.step(1), all.last().copied());
        assert_eq!(line.step(-1), all.get(all.len() - 2).copied());
        // Between two events both ways lead to a neighbour.
        line.go_to((line.marks[4].at + line.marks[5].at) * 0.5);
        assert_eq!(line.current(), None);
        assert_eq!((line.step(-1), line.step(1)), (Some(all[4]), Some(all[5])));
        for _ in 0..120 {
            line.advance(1.0 / 60.0);
        }
        assert_eq!(line.at, line.goal);
    }

    #[test]
    fn reads_dates_and_refuses_what_is_none() {
        let date = |year, month, week, day| {
            Some(RosharDate {
                year,
                month,
                week,
                day,
            })
        };
        assert_eq!(parse_date(" 1173.8.2.1"), date(1173, 8, 2, 1));
        assert_eq!(parse_date("-3300"), date(-3300, 0, 0, 0));
        assert_eq!(parse_date("1174.10"), date(1174, 10, 0, 0));
        for bad in [
            "",
            "-",
            "1173.",
            "1173.11",
            "1173.0",
            "1173.1.1.6",
            "1.1.1.1.1",
            "x",
        ] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
    }
}
