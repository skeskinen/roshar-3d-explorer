//! One year of the Rosharan calendar with its events, and how to read its dates.

use roshar_pack::{RosharDate, WorldPack};

use super::{
    ACTIVE_LINE, BODY, DRAWER_W, ExplorerHud, GOLD, HOVERED, HudAction, INK, LINE, MARGIN, PANEL,
    RADIUS, RAISED, SMALL, SOFT, STORMLIGHT, STRONG, TITLE, date_text, written_date,
};
use crate::painter::Rect;

/// Months and weeks are named after the numbers, which come from the names of the Heralds.
const NUMBERS: [&str; 10] = [
    "Jes", "Nan", "Chach", "Vev", "Palah", "Shash", "Betab", "Kak", "Tanat", "Ishi",
];
/// The same numbers at the end of a name.
const ENDINGS: [&str; 10] = [
    "es", "an", "ach", "ev", "ah", "ash", "ab", "ak", "at", "ish",
];

const EXPLANATION: &str = "\
Every column is a week of 5 days. 10 weeks make a month and 10 months a year: 500 days of 20 hours, \
about 1.1 of our years. A date goes from the year to the day, as far as it is known: 1173.5.8.4 is \
the 4th day of the 8th week of the 5th month. Its name says the same: Palahakev, from Palah, ak for \
8 and ev for 4. With \"about\" before it, a date is an estimate.";

/// Such as Palahakev for 5.8.4 (`The Way of Kings` heads chapters with such names).
pub(super) fn day_name(d: RosharDate) -> Option<String> {
    if d.day == 0 {
        return None;
    }
    let month = NUMBERS[d.month as usize - 1].trim_end_matches('i');
    let ending = |n: u8| ENDINGS[n as usize - 1];
    Some([month, ending(d.week), ending(d.day)].concat())
}

/// Whether `d` is a day, week, month or year that holds `other`, or the same.
fn holds(d: RosharDate, other: RosharDate) -> bool {
    let pairs = [
        (d.month, other.month),
        (d.week, other.week),
        (d.day, other.day),
    ];
    d.year == other.year && pairs.iter().all(|&(a, b)| a == 0 || a == b)
}

impl ExplorerHud {
    /// Events of exactly this date, no more and no less precise.
    pub(super) fn events_on(
        world: &WorldPack,
        date: RosharDate,
    ) -> impl Iterator<Item = usize> + '_ {
        let entries = world.lore.entries.iter().enumerate();
        entries
            .filter(move |(_, e)| e.event().is_some_and(|e| e.date == date))
            .map(|(i, _)| i)
    }

    /// What a click on a date of the calendar opens: its first event, or the one after the open one.
    pub(crate) fn event_on(&self, world: &WorldPack, date: RosharDate) -> Option<usize> {
        let mut events = Self::events_on(world, date);
        let first = events.next()?;
        let mut all = std::iter::once(first).chain(events);
        let open = self.entry();
        all.find(|&i| Some(i) == open);
        Some(all.next().unwrap_or(first))
    }

    pub(super) fn calendar(&mut self, (w, floor): (f32, f32), world: &WorldPack) {
        let Some(chosen) = self.timeline.as_ref().map(|line| self.date_of(world, line)) else {
            return;
        };
        // Between an open entry and the small map if there is room.
        let from = if self.entry().is_some() {
            MARGIN + DRAWER_W + 8.0
        } else {
            MARGIN
        };
        let to = if self.minimap_rect.x > 0.0 {
            self.minimap_rect.x - 14.0
        } else {
            w - MARGIN
        };
        let pw = (to - from).clamp(560.0, 640.0).min(w - 2.0 * MARGIN);
        let x = ((w - pw) * 0.5).min(to - pw).max(from).min(w - MARGIN - pw);
        // Ten months in two rows; a column is a week, as ten of them are wider than high.
        let block = (pw - 32.0 + 14.0) / 5.0;
        let pitch = (block - 14.0) / 10.0;
        let ph = 180.0 + 2.0 * (5.0 * pitch + 36.0);
        let r = Rect::new(x, (floor - ph).max(MARGIN), pw, ph);
        self.paint
            .rounded(r, RADIUS, [PANEL[0], PANEL[1], PANEL[2], 0.96]);
        self.paint.frame(r, RADIUS, LINE);
        self.panels.push(r);
        self.hits.retain(|(hit, _)| {
            let both = hit.intersect(r);
            both.w * both.h <= 0.0
        });
        let map = self.minimap_rect.intersect(r);
        if map.w * map.h > 0.0 {
            self.minimap_rect = Rect::default();
        }

        let (left, right) = (r.x + 16.0, r.x + r.w - 16.0);
        let year = chosen.year;
        let title = format!("The year {year}");
        self.paint.text(left, r.y + 30.0, &TITLE, &title);
        let close = Rect::new(right - 60.0, r.y + 10.0, 60.0, 26.0);
        self.button(close, "Close", HudAction::ToggleCalendar);
        let later = Rect::new(close.x - 72.0, close.y, 66.0, 26.0);
        self.button(later, "Later", HudAction::StepYear(1));
        let earlier = Rect::new(later.x - 76.0, close.y, 70.0, 26.0);
        self.button(earlier, "Earlier", HudAction::StepYear(-1));

        let mut pointed = None;
        for month in 1..=10_u8 {
            let i = month as usize - 1;
            let x = left + (i % 5) as f32 * block;
            let top = r.y + 48.0 + (i / 5) as f32 * (5.0 * pitch + 36.0);
            let date = |week, day| RosharDate {
                year,
                month,
                week,
                day,
            };
            let mut cell = |hud: &mut Self, r: Rect, date: RosharDate| {
                let events = Self::events_on(world, date).count();
                let hover = r.contains(hud.pointer);
                if hover {
                    pointed = Some(date);
                }
                hud.hits.push((r, HudAction::GoToDate(date)));
                (events, hover)
            };
            // The month itself, for what is not known more precisely.
            let head = Rect::new(x - 4.0, top, block - 8.0, 20.0);
            let (events, hover) = cell(self, head, date(0, 0));
            if hover {
                self.paint.rounded(head, 4.0, HOVERED);
            }
            let now = chosen.month == month;
            let style = STRONG.sized(13.0).color(if now { GOLD } else { INK });
            let end = self
                .paint
                .text(x, top + 14.5, &style, &format!("{month}  {}", NUMBERS[i]));
            for k in 0..events {
                self.paint
                    .dot(end + 10.0 + k as f32 * 8.0, top + 10.0, 2.6, STORMLIGHT);
            }
            for week in 1..=10_u8 {
                let x = x + (week - 1) as f32 * pitch;
                for day in 1..=5_u8 {
                    let y = top + 22.0 + (day - 1) as f32 * pitch;
                    let (date, c) = (date(week, day), Rect::new(x, y, pitch, pitch));
                    let (events, hover) = cell(self, c, date);
                    let c = Rect::new(x, y, pitch - 2.0, pitch - 2.0);
                    let color = match events {
                        _ if date == chosen => GOLD,
                        0 => RAISED,
                        1 => [0.20, 0.56, 0.72, 1.0],
                        _ => STORMLIGHT,
                    };
                    self.paint
                        .rounded(c, 2.0, if hover { HOVERED } else { color });
                    if chosen.month > 0 && chosen.day == 0 && holds(chosen, date) {
                        self.paint.frame(c, 2.0, GOLD);
                    } else if hover {
                        self.paint.frame(c, 2.0, ACTIVE_LINE);
                    }
                }
                // Under the days, what happened some time that week.
                let foot = Rect::new(x, top + 22.0 + 5.0 * pitch, pitch, 6.0);
                if Self::events_on(world, date(week, 0)).next().is_some() {
                    cell(self, foot, date(week, 0));
                    let line = Rect::new(foot.x, foot.y, pitch - 2.0, 3.0);
                    self.paint.rounded(line, 1.5, STORMLIGHT);
                }
            }
        }

        // What the pointer is at, else the chosen date.
        let y = r.y + 48.0 + 2.0 * (5.0 * pitch + 36.0) + 8.0;
        let shown = pointed.unwrap_or(chosen);
        let ink = if pointed.is_some() { STORMLIGHT } else { GOLD };
        let events: Vec<usize> = Self::events_on(world, shown).collect();
        // An estimated date says so.
        let first = events.first().and_then(|&i| world.lore.entries[i].event());
        let mut text = first.map_or_else(|| written_date(shown), date_text);
        if let Some(name) = day_name(shown) {
            text += &format!("  {name}");
        } else if shown.month > 0 {
            text += &format!("  {}", NUMBERS[shown.month as usize - 1]);
        }
        let end = self.paint.text(left, y + 12.0, &STRONG.color(ink), &text);
        let mut names = String::new();
        for &i in &events {
            names += if names.is_empty() { "" } else { ", " };
            names += &world.lore.entries[i].name;
        }
        let names = BODY.fit(&names, right - end - 14.0);
        self.paint.text(end + 14.0, y + 12.0, &BODY, &names);
        self.paint
            .rect(Rect::new(left, y + 22.0, r.w - 32.0, 1.0), LINE);
        let about = Rect::new(left, y + 30.0, r.w - 32.0, 0.0);
        self.paint.paragraph(about, &SMALL, SOFT, EXPLANATION);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_named_as_in_the_books() {
        let name = |month, week, day| {
            day_name(RosharDate {
                year: 1173,
                month,
                week,
                day,
            })
        };
        assert_eq!(name(5, 8, 4).as_deref(), Some("Palahakev"));
        assert_eq!(name(4, 10, 1).as_deref(), Some("Vevishes"));
        assert_eq!(name(10, 6, 2).as_deref(), Some("Ishashan"));
        assert_eq!(name(5, 8, 0), None);
    }
}
